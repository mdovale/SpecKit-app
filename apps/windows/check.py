"""Run the Windows app checks through SpecKit.Check and the published folder.

The window itself is not opened. Every host and engine call goes through the
same core library as SpecKit.exe.
"""

from __future__ import annotations

import argparse
import ctypes
import hashlib
import json
import os
import shutil
import struct
import subprocess
import time
import zipfile
from ctypes import wintypes
from pathlib import Path

HERE = Path(__file__).resolve().parent
HASHES = json.loads((HERE / "hashes.json").read_text(encoding="utf-8"))
DIGEST = HASHES["fixture_digest"]
ATOL = HASHES["asd_atol"]
RTOL = HASHES["asd_rtol"]
SETTINGS = [
    "--jdes",
    "40",
    "--kdes",
    "10",
    "--win",
    "kaiser",
    "--psll",
    "200",
    "--order",
    "0",
    "--olap",
    "0.5",
    "--scheduler",
    "vectorized_ltf",
    "--sample-rate-hz",
    "20",
    "--unit",
    "V",
]
psapi = ctypes.WinDLL("psapi", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
PROCESS_QUERY_INFORMATION = 0x0400
PROCESS_VM_READ = 0x0010
LIST_MODULES_ALL = 0x03


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def hex_to_float(text: str) -> float:
    return float.fromhex(text)


def load_reference(path: Path) -> dict:
    data = json.loads(path.read_text(encoding="utf-8"))
    arrays = {
        "f": [hex_to_float(item) for item in data["f"]],
        "nu": [hex_to_float(item) for item in data["nu"]],
        "asd": [hex_to_float(item) for item in data["arrays"]["asd"]],
        "asd_dev": [hex_to_float(item) for item in data["arrays"]["asd_dev"]],
        "asd_emp_dev": [hex_to_float(item) for item in data["arrays"]["asd_emp_dev"]],
    }
    return arrays


def close_enough(got, ref) -> dict:
    if len(got) != len(ref):
        return {"fail": True, "max_abs": None, "max_frac": None, "reason": "length"}
    max_abs = 0.0
    max_frac = 0.0
    fail = False
    for left, right in zip(got, ref):
        err = abs(left - right)
        limit = ATOL + RTOL * abs(right)
        frac = err / limit if limit else err
        max_abs = max(max_abs, err)
        max_frac = max(max_frac, frac)
        if err > limit:
            fail = True
    return {"fail": fail, "max_abs": max_abs, "max_frac": max_frac}


def write_npy(path: Path, values: list[float]) -> None:
    import numpy as np

    np.save(path, np.asarray(values, dtype="<f8"))


def fixture_values(n: int = 8000) -> list[float]:
    import numpy as np

    return np.random.default_rng(0).standard_normal(n).astype("<f8").tolist()


def write_table(path: Path, values: list[float], delimiter: str) -> None:
    rows = [f"n{delimiter}x"]
    for index, value in enumerate(values):
        rows.append(f"{index}{delimiter}{value!r}")
    path.write_text("\n".join(rows) + "\n", encoding="utf-8")


def write_npz(path: Path, values: list[float]) -> None:
    import numpy as np

    np.savez(
        path,
        x=np.asarray(values, dtype="<f8"),
        other=np.asarray(values[::-1], dtype="<f8"),
    )


def write_wav(path: Path, values: list[float], rate: int = 20) -> None:
    import numpy as np

    samples = np.clip(np.asarray(values) * 1000, -32767, 32767).astype("<i2")
    data = samples.tobytes()
    header = struct.pack(
        "<4sI4s4sIHHIIHH4sI",
        b"RIFF",
        36 + len(data),
        b"WAVE",
        b"fmt ",
        16,
        1,
        1,
        rate,
        rate * 2,
        2,
        16,
        b"data",
        len(data),
    )
    path.write_bytes(header + data)


def write_time_csv(path: Path, values: list[float], rate: float = 20.0) -> None:
    rows = ["t,x"]
    for index, value in enumerate(values):
        rows.append(f"{index / rate},{value!r}")
    path.write_text("\n".join(rows) + "\n", encoding="utf-8")


def run_check(
    publish: Path, data: Path, args: list[str], check: bool = True
) -> subprocess.CompletedProcess:
    exe = publish / "SpecKit.Check.exe"
    command = [
        str(exe),
        *args,
        "--runtime",
        str(publish / "runtime"),
        "--data",
        str(data),
    ]
    env = os.environ.copy()
    env["SPECKIT_RUNTIME"] = str(publish / "runtime")
    env["SPECKIT_HOST_DLL"] = str(publish / "speckit_host_c.dll")
    result = subprocess.run(
        command, check=False, capture_output=True, text=True, env=env
    )
    if check and result.returncode != 0:
        raise SystemExit(
            f"command failed ({result.returncode}): {' '.join(command)}\n{result.stdout}\n{result.stderr}"
        )
    return result


def rewrite_session(path: Path, mutator) -> None:
    tmp = path.with_suffix(".tmp.zip")
    with zipfile.ZipFile(path, "r") as source, zipfile.ZipFile(tmp, "w") as dest:
        for info in source.infolist():
            payload = source.read(info.filename)
            if info.filename == "session.json":
                manifest = json.loads(payload.decode("utf-8"))
                mutator(manifest)
                payload = json.dumps(manifest, separators=(",", ":")).encode("utf-8")
            dest.writestr(info, payload)
    tmp.replace(path)


def list_modules(pid: int) -> list[str]:
    handle = kernel32.OpenProcess(
        PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, False, pid
    )
    if not handle:
        raise OSError(f"OpenProcess failed for pid {pid}")
    try:
        needed = wintypes.DWORD()
        arr = (ctypes.c_void_p * 2048)()
        ok = psapi.EnumProcessModulesEx(
            handle,
            ctypes.byref(arr),
            ctypes.sizeof(arr),
            ctypes.byref(needed),
            LIST_MODULES_ALL,
        )
        if not ok:
            raise OSError("EnumProcessModulesEx failed")
        count = needed.value // ctypes.sizeof(ctypes.c_void_p)
        paths = []
        buf = ctypes.create_unicode_buffer(32768)
        for index in range(count):
            if psapi.GetModuleFileNameExW(
                handle, ctypes.c_void_p(arr[index]), buf, 32768
            ):
                paths.append(buf.value)
        return paths
    finally:
        kernel32.CloseHandle(handle)


def classify_module(path: str, publish: Path, data: Path) -> str:
    resolved = Path(path)
    for root, label in ((publish, "publish"), (data, "localappdata")):
        try:
            resolved.resolve().relative_to(root.resolve())
            return label
        except ValueError:
            pass
    # Windows Defender loads its scanner into every process.
    program_data = Path(os.environ.get("ProgramData", r"C:\ProgramData"))
    defender = program_data / "Microsoft" / "Windows Defender"
    if resolved.is_relative_to(defender):
        return "defender"
    windir = Path(os.environ.get("SystemRoot", r"C:\Windows")).resolve()
    try:
        resolved.resolve().relative_to(windir)
        return "windows"
    except ValueError:
        return "other"


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scratch", required=True, type=Path)
    parser.add_argument("--publish", type=Path)
    parser.add_argument("--fixture", required=True, type=Path)
    parser.add_argument("--reference", required=True, type=Path)
    return parser.parse_args()


def main() -> None:
    args = parse_args()
    scratch = args.scratch.resolve()
    publish = (args.publish or (scratch / "publish")).resolve()
    work = scratch / "check-work"
    if work.exists():
        shutil.rmtree(work)
    work.mkdir(parents=True)
    data = scratch / "check-data"
    if data.exists():
        shutil.rmtree(data)
    data.mkdir()
    results: dict = {}

    fixture = work / "fixture.npy"
    shutil.copy2(args.fixture, fixture)
    require = sha256_file(fixture)
    if require != "8067d1f523e897f6a25b60c561b63b0ae3c05345732ebc52839b1aa61a154378":
        raise SystemExit(f"fixture hash {require}")

    values = fixture_values()
    records = {
        ".npy": work / "record.npy",
        ".npz": work / "record.npz",
        ".csv": work / "record.csv",
        ".tsv": work / "record.tsv",
        ".wav": work / "record.wav",
    }
    write_npy(records[".npy"], values)
    write_npz(records[".npz"], values)
    write_table(records[".csv"], values, ",")
    write_table(records[".tsv"], values, "\t")
    write_wav(records[".wav"], values)

    # Reference case with Numba
    session = work / "reference.speckitsession"
    run_check(
        publish,
        data,
        [
            "create",
            str(fixture),
            "--out",
            str(session),
            "--storage",
            "embedded",
            *SETTINGS,
        ],
    )
    replay = json.loads(run_check(publish, data, ["replay", str(session)]).stdout)
    results["reference_numba"] = {
        "status": replay.get("status"),
        "digest": replay.get("plan_digest"),
        "bins": replay.get("bins"),
        "engine_label": replay.get("engine_label"),
        "versions": (replay.get("engine") or {}).get("versions"),
    }

    # The saved arrays against direct SpecKit, stored as hexadecimal floats.
    ref = load_reference(args.reference)
    saved = read_session_arrays(session)
    comparisons = {}
    max_frac = 0.0
    for name in ("f", "asd", "asd_dev", "asd_emp_dev", "nu"):
        comparisons[name] = close_enough(saved[name], ref[name])
        max_frac = max(max_frac, comparisons[name]["max_frac"] or 0)
    results["reference_numba"]["comparisons"] = comparisons
    results["reference_numba"]["max_frac_of_limit"] = max_frac
    results["reference_numba"]["pass"] = (
        replay.get("status") == "verified"
        and replay.get("plan_digest") == DIGEST
        and replay.get("bins") == 33
        and all(not item["fail"] for item in comparisons.values())
        and (replay.get("engine") or {}).get("versions", {}).get("python") == "3.14.2"
        and (replay.get("engine") or {}).get("versions", {}).get("numpy") == "2.4.6"
    )

    # Formats and storage
    format_results = {}
    for suffix, path in records.items():
        extra = []
        if suffix == ".npz":
            extra = ["--channel", "x"]
        if suffix in {".csv", ".tsv"}:
            extra = ["--channel", "x", "--csv-header", "present"]
        for storage in ("embedded", "linked"):
            out = work / f"{suffix[1:]}-{storage}.speckitsession"
            create_args = [
                "create",
                str(path),
                "--out",
                str(out),
                "--storage",
                storage,
                *SETTINGS,
                *extra,
            ]
            run_check(publish, data, create_args)
            replay_args = ["replay", str(out)]
            if storage == "linked":
                replay_args += ["--source", str(path)]
            replayed = json.loads(run_check(publish, data, replay_args).stdout)
            exports = {}
            for fmt in ("png", "svg", "pdf", "script"):
                dest = (
                    work / f"{suffix[1:]}-{storage}.{fmt if fmt != 'script' else 'py'}"
                )
                export_args = ["export", str(out), "--format", fmt, "--out", str(dest)]
                if storage == "linked":
                    export_args += ["--source", str(path)]
                run_check(publish, data, export_args)
                exports[fmt] = dest.stat().st_size
            format_results[f"{suffix}-{storage}"] = {
                "status": replayed.get("status"),
                "exports": exports,
                "pass": replayed.get("status") == "verified"
                and all(size > 0 for size in exports.values()),
            }
    results["formats"] = format_results

    # Calibration, range, NaN repair
    dirty = list(values)
    dirty[1000] = float("nan")
    dirty_path = work / "dirty.npy"
    write_npy(dirty_path, dirty)
    repair_session = work / "repair.speckitsession"
    run_check(
        publish,
        data,
        [
            "create",
            str(dirty_path),
            "--out",
            str(repair_session),
            "--storage",
            "embedded",
            *SETTINGS,
            "--gain",
            "2",
            "--offset",
            "0.25",
            "--start",
            "8",
            "--stop",
            "3900",
            "--repair",
            "interpolate_nonfinite",
        ],
    )
    repair_replay = json.loads(
        run_check(publish, data, ["replay", str(repair_session)]).stdout
    )
    results["repair"] = {
        "status": repair_replay.get("status"),
        "pass": repair_replay.get("status") == "verified",
    }

    # Time column
    time_path = work / "time.csv"
    write_time_csv(time_path, values)
    time_session = work / "time.speckitsession"
    run_check(
        publish,
        data,
        [
            "create",
            str(time_path),
            "--out",
            str(time_session),
            "--storage",
            "embedded",
            "--channel",
            "x",
            "--time-column",
            "t",
            "--csv-header",
            "present",
            "--unit",
            "V",
            "--jdes",
            "40",
            "--kdes",
            "10",
            "--win",
            "kaiser",
            "--psll",
            "200",
            "--order",
            "0",
            "--olap",
            "0.5",
            "--scheduler",
            "vectorized_ltf",
        ],
    )
    time_replay = json.loads(
        run_check(publish, data, ["replay", str(time_session)]).stdout
    )
    results["time_column"] = {
        "status": time_replay.get("status"),
        "pass": time_replay.get("status") == "verified",
    }

    # Changed linked source
    linked = work / "linked-change.speckitsession"
    linked_src = work / "linked-src.npy"
    shutil.copy2(fixture, linked_src)
    run_check(
        publish,
        data,
        [
            "create",
            str(linked_src),
            "--out",
            str(linked),
            "--storage",
            "linked",
            *SETTINGS,
        ],
    )
    blob = bytearray(linked_src.read_bytes())
    blob[-1] ^= 1
    linked_src.write_bytes(blob)
    changed = run_check(
        publish, data, ["replay", str(linked), "--source", str(linked_src)], check=False
    )
    results["changed_source"] = {
        "returncode": changed.returncode,
        "stderr": changed.stderr.strip(),
        "stdout": changed.stdout.strip(),
        "pass": changed.returncode != 0,
    }

    # Missing link
    missing = work / "linked-missing.speckitsession"
    missing_src = work / "linked-missing.npy"
    shutil.copy2(fixture, missing_src)
    run_check(
        publish,
        data,
        [
            "create",
            str(missing_src),
            "--out",
            str(missing),
            "--storage",
            "linked",
            *SETTINGS,
        ],
    )
    missing_src.unlink()
    missing_replay = run_check(publish, data, ["replay", str(missing)], check=False)
    missing_json = (
        json.loads(missing_replay.stdout) if missing_replay.stdout.strip() else {}
    )
    results["missing_link"] = {
        "status": missing_json.get("status"),
        "pass": missing_json.get("status") == "needs_source",
    }

    # Altered digest
    digest_session = work / "digest.speckitsession"
    shutil.copy2(session, digest_session)

    def alter_digest(manifest: dict) -> None:
        digest = manifest["analyses"][0]["plan_digest"]
        manifest["analyses"][0]["plan_digest"] = (
            "0" if digest[0] != "0" else "1"
        ) + digest[1:]

    rewrite_session(digest_session, alter_digest)
    digest_replay = run_check(
        publish, data, ["replay", str(digest_session)], check=False
    )
    digest_json = (
        json.loads(digest_replay.stdout)
        if digest_replay.stdout.strip().startswith("{")
        else {}
    )
    results["altered_digest"] = {
        "status": digest_json.get("status"),
        "reasons": digest_json.get("reasons"),
        "pass": digest_json.get("status") == "mismatch",
    }

    # Altered version pin
    pin_session = work / "pin.speckitsession"
    shutil.copy2(session, pin_session)

    def alter_pin(manifest: dict) -> None:
        manifest["analyses"][0]["engine"]["versions"]["numpy"] = "0.0.0"

    rewrite_session(pin_session, alter_pin)
    pin_replay = run_check(publish, data, ["replay", str(pin_session)], check=False)
    pin_json = (
        json.loads(pin_replay.stdout)
        if pin_replay.stdout.strip().startswith("{")
        else {}
    )
    results["altered_pin"] = {
        "status": pin_json.get("status"),
        "reasons": pin_json.get("reasons"),
        "pass": pin_json.get("status") == "mismatch",
    }

    # Prototype schema
    schema_session = work / "schema.speckitsession"
    shutil.copy2(session, schema_session)

    def alter_schema(manifest: dict) -> None:
        manifest["schema"] = "speckit-session-spike/1"

    rewrite_session(schema_session, alter_schema)
    schema_replay = run_check(
        publish, data, ["replay", str(schema_session)], check=False
    )
    results["schema_spike"] = {
        "returncode": schema_replay.returncode,
        "stderr": schema_replay.stderr.strip(),
        "pass": schema_replay.returncode != 0
        and "unsupported schema" in schema_replay.stderr,
    }

    # Path with spaces and non-ASCII
    odd = work / "copy path café"
    odd.mkdir()
    odd_src = odd / "récord.npy"
    shutil.copy2(fixture, odd_src)
    odd_session = odd / "séssion.speckitsession"
    run_check(
        publish,
        data,
        [
            "create",
            str(odd_src),
            "--out",
            str(odd_session),
            "--storage",
            "embedded",
            *SETTINGS,
        ],
    )
    odd_replay = json.loads(
        run_check(publish, data, ["replay", str(odd_session)]).stdout
    )
    results["unicode_path"] = {
        "status": odd_replay.get("status"),
        "pass": odd_replay.get("status") == "verified",
    }

    # NumPy fallback copies
    numpy_publish = scratch / "publish-no-numba"
    if numpy_publish.exists():
        shutil.rmtree(numpy_publish)
    shutil.copytree(publish, numpy_publish)
    shutil.rmtree(numpy_publish / "runtime" / "Lib" / "site-packages" / "numba")
    numpy_data = scratch / "check-data-numpy"
    numpy_data.mkdir(exist_ok=True)
    numpy_desc = json.loads(run_check(numpy_publish, numpy_data, ["describe"]).stdout)
    numpy_session = work / "numpy.speckitsession"
    run_check(
        numpy_publish,
        numpy_data,
        [
            "create",
            str(fixture),
            "--out",
            str(numpy_session),
            "--storage",
            "embedded",
            *SETTINGS,
        ],
    )
    numpy_replay = json.loads(
        run_check(numpy_publish, numpy_data, ["replay", str(numpy_session)]).stdout
    )
    numpy_saved = read_session_arrays(numpy_session)
    numpy_cmp = {
        name: close_enough(numpy_saved[name], ref[name])
        for name in ("f", "asd", "asd_dev", "nu")
    }
    numpy_frac = max(item["max_frac"] or 0 for item in numpy_cmp.values())
    results["numpy_fallback"] = {
        "backend": numpy_desc.get("backend"),
        "reason": numpy_desc.get("fallback_reason"),
        "status": numpy_replay.get("status"),
        "engine_label": numpy_replay.get("engine_label"),
        "max_frac_of_limit": numpy_frac,
        "pass": numpy_desc.get("backend") == "numpy_fallback"
        and bool(numpy_desc.get("fallback_reason"))
        and numpy_replay.get("status") == "verified"
        and all(not item["fail"] for item in numpy_cmp.values()),
    }

    broken_publish = scratch / "publish-no-llvmlite"
    if broken_publish.exists():
        shutil.rmtree(broken_publish)
    shutil.copytree(publish, broken_publish)
    dll = (
        broken_publish
        / "runtime"
        / "Lib"
        / "site-packages"
        / "llvmlite"
        / "binding"
        / "llvmlite.dll"
    )
    dll.unlink()
    broken_data = scratch / "check-data-llvmlite"
    broken_data.mkdir(exist_ok=True)
    broken_desc = json.loads(
        run_check(broken_publish, broken_data, ["describe"]).stdout
    )
    results["llvmlite_missing"] = {
        "backend": broken_desc.get("backend"),
        "reason": broken_desc.get("fallback_reason"),
        "pass": broken_desc.get("backend") == "numpy_fallback"
        and bool(broken_desc.get("fallback_reason")),
    }

    # First launch empty cache and next start
    cold_data = scratch / "cache-cold"
    if cold_data.exists():
        shutil.rmtree(cold_data)
    t0 = time.perf_counter()
    cold = json.loads(run_check(publish, cold_data, ["warmup"]).stdout)
    t1 = time.perf_counter()
    warm = json.loads(run_check(publish, cold_data, ["warmup"]).stdout)
    t2 = time.perf_counter()
    results["warmup"] = {
        "cold_total_s": cold.get("total_s"),
        "cold_wall_s": t1 - t0,
        "cold_steps": cold.get("steps"),
        "warm_total_s": warm.get("total_s"),
        "warm_wall_s": t2 - t1,
        "warm_steps": warm.get("steps"),
        "pass": True,
    }

    # Kill engine between calculations
    kill_data = scratch / "check-data-kill"
    if kill_data.exists():
        shutil.rmtree(kill_data)
    kill_data.mkdir()
    kill_session = work / "kill.speckitsession"
    killed = json.loads(
        run_check(
            publish,
            kill_data,
            ["kill-engine", str(fixture), "--out", str(kill_session), *SETTINGS],
        ).stdout
    )
    leftovers = (
        list((kill_data / "samples").glob("*.f64"))
        if (kill_data / "samples").exists()
        else []
    )
    results["kill_between"] = {
        "identical": killed.get("identical"),
        "sample_files": killed.get("sample_files"),
        "leftovers": [str(path) for path in leftovers],
        "pass": bool(killed.get("identical")) and not leftovers,
    }

    # Kill app process: engine must not stay behind
    hold_src = work / "hold.npy"
    write_npy(hold_src, fixture_values(1_000_000))
    hold_data = scratch / "check-data-hold"
    if hold_data.exists():
        shutil.rmtree(hold_data)
    hold_data.mkdir()
    env = os.environ.copy()
    env["SPECKIT_RUNTIME"] = str(publish / "runtime")
    env["SPECKIT_HOST_DLL"] = str(publish / "speckit_host_c.dll")
    holder = subprocess.Popen(
        [
            str(publish / "SpecKit.Check.exe"),
            "hold-compute",
            str(hold_src),
            "--sample-rate-hz",
            "20",
            "--unit",
            "V",
            "--runtime",
            str(publish / "runtime"),
            "--data",
            str(hold_data),
        ],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        env=env,
    )
    engine_pid_line = holder.stdout.readline().strip() if holder.stdout else ""
    time.sleep(1.0)
    holder.kill()
    holder.wait(timeout=30)
    engine_alive = False
    if engine_pid_line.isdigit():
        deadline = time.perf_counter() + 15
        while time.perf_counter() < deadline:
            if not pid_running(int(engine_pid_line)):
                engine_alive = False
                break
            engine_alive = True
            time.sleep(0.2)
    results["kill_app"] = {
        "engine_pid": engine_pid_line,
        "engine_alive_after_kill": engine_alive,
        "pass": engine_pid_line.isdigit() and not engine_alive,
    }

    during_src = work / "during.npy"
    write_npy(during_src, fixture_values(1_000_000))
    during_data = scratch / "check-data-during"
    if during_data.exists():
        shutil.rmtree(during_data)
    during_data.mkdir()
    during_holder = subprocess.Popen(
        [
            str(publish / "SpecKit.Check.exe"),
            "hold-compute",
            str(during_src),
            "--sample-rate-hz",
            "20",
            "--unit",
            "V",
            "--runtime",
            str(publish / "runtime"),
            "--data",
            str(during_data),
        ],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        env=env,
    )
    during_pid = during_holder.stdout.readline().strip() if during_holder.stdout else ""
    time.sleep(0.8)
    if during_pid.isdigit():
        subprocess.run(
            ["taskkill", "/PID", during_pid, "/F"], capture_output=True, check=False
        )
    _, during_err = during_holder.communicate(timeout=60)
    recover_session = work / "during-recover.speckitsession"
    run_check(
        publish,
        during_data,
        [
            "create",
            str(fixture),
            "--out",
            str(recover_session),
            "--storage",
            "embedded",
            *SETTINGS,
        ],
    )
    recover = json.loads(
        run_check(publish, during_data, ["replay", str(recover_session)]).stdout
    )
    during_left = (
        list((during_data / "samples").glob("*.f64"))
        if (during_data / "samples").exists()
        else []
    )
    results["kill_during"] = {
        "engine_pid": during_pid,
        "holder_returncode": during_holder.returncode,
        "stderr": (during_err or "").strip(),
        "recover_status": recover.get("status"),
        "recover_digest": recover.get("plan_digest"),
        "leftovers": [str(path) for path in during_left],
        "pass": recover.get("status") == "verified"
        and recover.get("plan_digest") == DIGEST
        and not during_left,
    }

    # Isolation: modules of a describe process, and writes
    iso_data = scratch / "check-data-iso"
    if iso_data.exists():
        shutil.rmtree(iso_data)
    iso_data.mkdir()
    before = snapshot_tree(publish)
    # A long calculation keeps both processes alive with every library loaded.
    long_record = work / "long.npy"
    write_npy(long_record, fixture_values(4_000_000))
    holder = subprocess.Popen(
        [
            str(publish / "SpecKit.Check.exe"),
            "hold-compute",
            str(long_record),
            "--sample-rate-hz",
            "20",
            "--runtime",
            str(publish / "runtime"),
            "--data",
            str(iso_data),
        ],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        env=env,
    )
    engine_pid = int(holder.stdout.readline())
    time.sleep(1.0)
    engine_modules = list_modules(engine_pid)
    modules = list_modules(holder.pid) + engine_modules
    holder.communicate(timeout=300)
    after = snapshot_tree(publish)
    names = {Path(path).name.lower() for path in engine_modules}
    origins = {}
    for path in modules:
        origins.setdefault(classify_module(path, publish, iso_data), []).append(path)
    results["isolation"] = {
        "publish_bytes": sum(
            path.stat().st_size for path in publish.rglob("*") if path.is_file()
        ),
        "publish_unchanged": before == after,
        "other_modules": origins.get("other", []),
        "defender_modules": sorted(set(origins.get("defender", []))),
        "n_engine_modules": len(engine_modules),
        "pass": before == after
        and holder.returncode == 0
        and {"python314.dll", "llvmlite.dll"} <= names
        and not origins.get("other"),
    }

    reports = scratch / "reports"
    reports.mkdir(exist_ok=True)
    (reports / "check-results.json").write_text(
        json.dumps(results, indent=2) + "\n", encoding="utf-8"
    )
    print(json.dumps(results, indent=2))
    failed = [
        name
        for name, item in results.items()
        if isinstance(item, dict) and item.get("pass") is False
    ]
    if failed:
        raise SystemExit("failed: " + ", ".join(failed))
    nested_fail = []
    for key, item in results.get("formats", {}).items():
        if not item.get("pass"):
            nested_fail.append(key)
    if nested_fail:
        raise SystemExit("failed formats: " + ", ".join(nested_fail))


def read_session_arrays(session: Path) -> dict:
    from io import BytesIO

    import numpy as np

    arrays = {}
    with zipfile.ZipFile(session) as archive:
        for name in archive.namelist():
            normalized = name.replace("\\", "/")
            if normalized.endswith(".npy") and normalized.startswith("results/"):
                stem = Path(name).stem
                arrays[stem] = (
                    np.load(BytesIO(archive.read(name))).astype(float).tolist()
                )
    return arrays


def snapshot_tree(root: Path) -> dict[str, str]:
    records = {}
    for path in sorted(root.rglob("*")):
        if path.is_file():
            records[str(path.relative_to(root)).replace("\\", "/")] = sha256_file(path)
    return records


def pid_running(pid: int) -> bool:
    handle = kernel32.OpenProcess(PROCESS_QUERY_INFORMATION, False, pid)
    if not handle:
        return False
    kernel32.CloseHandle(handle)
    return True


if __name__ == "__main__":
    main()
