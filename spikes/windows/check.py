"""Run the Windows engine-bundle checks against a built runtime.

The checker talks to spike_engine.py over the framed stdin/stdout protocol.
It uses the bundle interpreter. A tool interpreter is not required.
"""

from __future__ import annotations

import argparse
import ctypes
import hashlib
import json
import os
import shutil
import stat
import struct
import subprocess
import time
from ctypes import wintypes
from pathlib import Path

HERE = Path(__file__).resolve().parent
HASHES = json.loads((HERE / "hashes.json").read_text(encoding="utf-8"))
DIGEST = HASHES["fixture_digest"]
ATOL = HASHES["asd_atol"]
RTOL = HASHES["asd_rtol"]
WHEEL_SHA = HASHES["speckit"]["sha256"]
SETTINGS = {
    "Jdes": 40,
    "Kdes": 10,
    "win": "kaiser",
    "psll": 200,
    "order": 0,
    "olap": 0.5,
    "scheduler": "vectorized_ltf",
}
WATCH_DLLS = (
    "vcruntime140.dll",
    "vcruntime140_1.dll",
    "msvcp140.dll",
    "msvcp140_1.dll",
    "msvcp140_2.dll",
    "vcomp140.dll",
    "concrt140.dll",
    "libiomp5md.dll",
    "libomp140.x86_64.dll",
)
OS_SYSTEM32 = {
    "ntdll.dll",
    "kernel32.dll",
    "kernelbase.dll",
    "ucrtbase.dll",
    "ws2_32.dll",
    "rpcrt4.dll",
    "version.dll",
    "advapi32.dll",
    "msvcrt.dll",
    "sechost.dll",
    "bcrypt.dll",
    "bcryptprimitives.dll",
    "oleaut32.dll",
    "msvcp_win.dll",
    "propsys.dll",
    "combase.dll",
    "ole32.dll",
    "gdi32.dll",
    "win32u.dll",
    "gdi32full.dll",
    "user32.dll",
    "iphlpapi.dll",
    "kernel.appcore.dll",
    "clbcatq.dll",
    "amsi.dll",
    "userenv.dll",
    "profapi.dll",
    "shell32.dll",
}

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


def hash_tree(root: Path) -> dict[str, str]:
    records = {}
    for path in sorted(root.rglob("*")):
        if path.is_file():
            records[str(path.relative_to(root)).replace("\\", "/")] = sha256_file(path)
    return records


def np():
    import numpy

    return numpy


def fixture_samples(n: int = 8000):
    numpy = np()
    return numpy.random.default_rng(0).standard_normal(n).astype("<f8")


def write_samples(path: Path, samples) -> None:
    numpy = np()
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(numpy.asarray(samples, dtype="<f8").tobytes())


def request_base(samples_path: Path, stop: int) -> dict:
    return {
        "schema_version": 0,
        "samples_path": str(samples_path),
        "sample_rate_hz": 20.0,
        "start": 0,
        "stop": stop,
        "gain": 1.0,
        "offset": 0.0,
        "repairs": [],
        "settings": SETTINGS,
        "uncertainty": {"kind": "analytic", "sigma": 1},
    }


def exchange(process: subprocess.Popen, message: dict) -> tuple[dict, dict]:
    text = json.dumps(message).encode()
    process.stdin.write(struct.pack("<I", len(text)) + text)
    process.stdin.flush()
    size = struct.unpack("<I", process.stdout.read(4))[0]
    reply = json.loads(process.stdout.read(size))
    numpy = np()
    arrays = {
        name: numpy.frombuffer(process.stdout.read(8 * count), "<f8").copy()
        for name, count in reply.get("arrays", [])
    }
    return reply, arrays


def start_engine(
    runtime: Path,
    cache_dir: Path,
    extra_env: dict | None = None,
    isolated_env: bool = False,
) -> subprocess.Popen:
    python = runtime / "python.exe"
    engine = runtime / "engine" / "spike_engine.py"
    cache_dir.mkdir(parents=True, exist_ok=True)
    mpl = cache_dir / "matplotlib"
    numba = cache_dir / "numba"
    mpl.mkdir(exist_ok=True)
    numba.mkdir(exist_ok=True)
    if isolated_env:
        system_root = os.environ["SystemRoot"]
        env = {
            "SystemRoot": system_root,
            "TEMP": os.environ.get("TEMP", str(cache_dir)),
            "TMP": os.environ.get("TMP", str(cache_dir)),
            "PATH": str(Path(system_root) / "System32"),
        }
    else:
        env = os.environ.copy()
    env["MPLCONFIGDIR"] = str(mpl)
    env["NUMBA_CACHE_DIR"] = str(numba)
    if extra_env:
        env.update(extra_env)
    return subprocess.Popen(
        [str(python), "-I", "-B", str(engine), WHEEL_SHA],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        env=env,
        cwd=str(runtime),
    )


def stop_engine(process: subprocess.Popen) -> int:
    if process.stdin and not process.stdin.closed:
        process.stdin.close()
    try:
        return process.wait(timeout=60)
    except subprocess.TimeoutExpired:
        process.kill()
        return process.wait(timeout=30)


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
        get_name = psapi.GetModuleFileNameExW
        for index in range(count):
            if get_name(handle, ctypes.c_void_p(arr[index]), buf, 32768):
                paths.append(buf.value)
        return paths
    finally:
        kernel32.CloseHandle(handle)


def classify_module(path: str, bundle: Path) -> str:
    resolved = Path(path)
    try:
        resolved.resolve().relative_to(bundle.resolve())
        return "bundle"
    except ValueError:
        pass
    windir = Path(os.environ.get("SystemRoot", r"C:\Windows")).resolve()
    try:
        resolved.resolve().relative_to(windir)
        return "windows"
    except ValueError:
        return "other"


def close_enough(got, ref) -> dict:
    numpy = np()
    got = numpy.asarray(got)
    ref = numpy.asarray(ref)
    nan_mismatch = bool(numpy.any(numpy.isnan(got) != numpy.isnan(ref)))
    comparable = ~numpy.isnan(got) & ~numpy.isnan(ref)
    err = numpy.abs(got - ref)
    limit = ATOL + RTOL * numpy.abs(ref)
    fail = nan_mismatch or bool(numpy.any(comparable & (err > limit)))
    max_abs = float(numpy.max(err[comparable])) if numpy.any(comparable) else 0.0
    return {"max_abs": max_abs, "fail": fail}


def set_readonly(root: Path, readonly: bool) -> None:
    if not root.exists():
        return
    for path in [root, *root.rglob("*")]:
        mode = path.stat().st_mode
        if readonly:
            path.chmod(mode & ~stat.S_IWRITE)
        else:
            path.chmod(mode | stat.S_IWRITE)


def tcp_for_pid(pid: int) -> list[str]:
    output = subprocess.run(
        ["netstat", "-ano"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    hits = []
    for line in output.splitlines():
        parts = line.split()
        if parts and parts[-1] == str(pid) and parts[0] in {"TCP", "UDP"}:
            hits.append(line.strip())
    return hits


def copy_runtime(source: Path, dest: Path) -> None:
    if dest.exists():
        shutil.rmtree(dest)
    shutil.copytree(source, dest)


def matplotlib_candidate_paths() -> list[Path]:
    # Use the profile path. A Store tool interpreter can redirect LOCALAPPDATA.
    profile = Path(os.environ.get("USERPROFILE", ""))
    return [
        profile / "AppData" / "Local" / "matplotlib",
        profile / ".matplotlib",
        Path(os.environ.get("TEMP", ".")) / "matplotlib",
    ]


def snapshot_matplotlib_path(path: Path) -> dict:
    if not path.exists():
        return {"exists": False, "files": []}
    files = []
    if path.is_file():
        info = path.stat()
        files.append(
            {
                "name": path.name,
                "size": info.st_size,
                "mtime_ns": str(info.st_mtime_ns),
            }
        )
    else:
        for item in sorted(
            path.rglob("*"), key=lambda entry: entry.relative_to(path).as_posix()
        ):
            if item.is_file():
                info = item.stat()
                files.append(
                    {
                        "name": item.relative_to(path).as_posix(),
                        "size": info.st_size,
                        "mtime_ns": str(info.st_mtime_ns),
                    }
                )
    return {"exists": True, "files": files}


def snapshot_matplotlib() -> dict:
    return {
        str(path): snapshot_matplotlib_path(path)
        for path in matplotlib_candidate_paths()
    }


def matplotlib_snapshot_file(scratch: Path) -> Path:
    return scratch / "reports" / "matplotlib-before.json"


def write_matplotlib_snapshot(scratch: Path) -> None:
    reports = scratch / "reports"
    reports.mkdir(parents=True, exist_ok=True)
    snapshot = {"taken": "before_checks", "paths": snapshot_matplotlib()}
    matplotlib_snapshot_file(scratch).write_text(
        json.dumps(snapshot, indent=2) + "\n", encoding="utf-8"
    )


def load_matplotlib_snapshot(scratch: Path) -> dict:
    path = matplotlib_snapshot_file(scratch)
    if path.is_file():
        return json.loads(path.read_text(encoding="utf-8"))
    # Without an earlier snapshot, any Matplotlib folder counts as left behind.
    return {"taken": None, "paths": {}}


def compare_matplotlib(before: dict, after: dict) -> tuple[list[str], list[str]]:
    leftovers = []
    present_before = []
    for path in matplotlib_candidate_paths():
        key = str(path)
        previous = before.get("paths", {}).get(key, {"exists": False, "files": []})
        current = after.get(key, {"exists": False, "files": []})
        if not previous["exists"] and not current["exists"]:
            continue
        unchanged = (
            previous["exists"]
            and current["exists"]
            and previous["files"] == current["files"]
        )
        if unchanged:
            present_before.append(key)
            continue
        leftovers.append(key)
    return leftovers, present_before


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scratch", required=True, type=Path)
    parser.add_argument("--runtime", type=Path)
    parser.add_argument("--reference", type=Path)
    parser.add_argument(
        "--checks",
        default="1,2,3,4,5,6,7,8,9",
        help="comma-separated check numbers",
    )
    return parser.parse_args()


def check_parity(runtime: Path, scratch: Path, reference: Path | None) -> dict:
    samples = fixture_samples()
    samples_path = scratch / "work" / "fixture.f64"
    write_samples(samples_path, samples)
    cache = scratch / "cache-user"
    process = start_engine(runtime, cache)
    try:
        describe, _ = exchange(
            process, {"id": 1, "schema_version": 0, "op": "describe"}
        )
        compute, arrays = exchange(
            process, request_base(samples_path, 8000) | {"id": 2, "op": "compute"}
        )
        freq = float(arrays["f"][len(arrays["f"]) // 2])
        single, sb = exchange(
            process,
            request_base(samples_path, 8000)
            | {
                "id": 3,
                "op": "single_bin",
                "frequency_hz": freq,
                "segment_length": 257,
            },
        )
    finally:
        stop_engine(process)

    backend = describe["engine"]["backend"]
    digest_ok = compute.get("plan_digest") == DIGEST
    comparisons = {}
    if reference is not None:
        ref = np().load(reference)
        for name in ("f", "nu", "asd", "asd_dev", "asd_emp_dev"):
            comparisons[name] = close_enough(arrays[name], ref[name])
        for name, key in (
            ("f", "sb_f"),
            ("nu", "sb_nu"),
            ("asd", "sb_asd"),
            ("asd_dev", "sb_asd_dev"),
            ("asd_emp_dev", "sb_asd_emp_dev"),
        ):
            comparisons["single_" + name] = close_enough(sb[name], ref[key])
        parity_ok = all(not item["fail"] for item in comparisons.values())
    else:
        parity_ok = False
        comparisons["error"] = "reference arrays were not provided"
    passed = (
        describe["ok"]
        and compute["ok"]
        and single["ok"]
        and backend == "numba"
        and digest_ok
        and parity_ok
    )
    return {
        "pass": passed,
        "backend": backend,
        "digest": compute.get("plan_digest"),
        "comparisons": comparisons,
        "single_bin_hz": freq,
        "single_bin_L": 257,
    }


def check_isolation(runtime: Path, scratch: Path) -> dict:
    reloc = scratch / "copy path café"
    copy_runtime(runtime, reloc)
    samples_path = scratch / "work" / "iso.f64"
    write_samples(samples_path, fixture_samples())
    process = start_engine(reloc, scratch / "cache-iso", isolated_env=True)
    try:
        reply, _ = exchange(
            process, request_base(samples_path, 8000) | {"id": 1, "op": "compute"}
        )
        modules = list_modules(process.pid)
    finally:
        stop_engine(process)

    origins = {"bundle": [], "windows": [], "other": []}
    watched = []
    system32_non_os = []
    for path in modules:
        origin = classify_module(path, reloc)
        origins[origin].append(path)
        name = Path(path).name.lower()
        if name in WATCH_DLLS or "msvcp140" in name or "vcomp" in name or "mkl" in name:
            watched.append({"path": path, "origin": origin})
        if origin == "windows" and name not in OS_SYSTEM32:
            system32_non_os.append(path)
    other = origins["other"]
    passed = (
        reply["ok"]
        and reply["engine"]["backend"] == "numba"
        and not origins["other"]
        and not system32_non_os
        and all(item["origin"] == "bundle" for item in watched)
    )
    return {
        "pass": passed,
        "relocated_runtime": str(reloc),
        "n_modules": len(modules),
        "n_bundle": len(origins["bundle"]),
        "n_windows": len(origins["windows"]),
        "other": other,
        "system32_non_os": system32_non_os,
        "watched": watched,
        "windows_modules": origins["windows"],
    }


def check_offline(runtime: Path, scratch: Path) -> dict:
    samples_path = scratch / "work" / "offline.f64"
    write_samples(samples_path, fixture_samples())
    process = start_engine(runtime, scratch / "cache-offline")
    try:
        exchange(process, {"id": 1, "schema_version": 0, "op": "describe"})
        sockets = tcp_for_pid(process.pid)
        reply, _ = exchange(
            process, request_base(samples_path, 8000) | {"id": 2, "op": "compute"}
        )
        sockets += tcp_for_pid(process.pid)
    finally:
        stop_engine(process)
    unique = sorted(set(sockets))
    return {
        "pass": reply["ok"] and not unique,
        "sockets": unique,
        "does_not_prove": [
            "the adapter was left enabled",
            "the firewall was not edited",
            "a later code path could still open a socket",
            "Windows itself may still use the network",
        ],
    }


def check_readonly_cache(runtime: Path, scratch: Path) -> dict:
    before = hash_tree(runtime)
    set_readonly(runtime, True)
    samples_path = scratch / "work" / "readonly.f64"
    write_samples(samples_path, fixture_samples())
    cache = scratch / "cache-readonly"
    process = start_engine(runtime, cache)
    try:
        reply, _ = exchange(
            process, request_base(samples_path, 8000) | {"id": 1, "op": "compute"}
        )
    finally:
        stop_engine(process)
        set_readonly(runtime, False)
    after = hash_tree(runtime)
    pycache = [str(path) for path in runtime.rglob("__pycache__")]
    cache_files = [str(path) for path in cache.rglob("*") if path.is_file()]
    passed = reply["ok"] and before == after and not pycache and bool(cache_files)
    return {
        "pass": passed,
        "hashes_unchanged": before == after,
        "pycache": pycache,
        "n_cache_files": len(cache_files),
        "backend": reply["engine"]["backend"],
    }


def time_compute(runtime: Path, scratch: Path, n: int, cache: Path) -> dict:
    samples_path = scratch / "work" / f"time-{n}.f64"
    if n == 8000:
        samples = fixture_samples()
    else:
        samples = np().random.default_rng(0).standard_normal(n).astype("<f8")
    write_samples(samples_path, samples)
    t0 = time.perf_counter()
    process = start_engine(runtime, cache)
    describe, _ = exchange(process, {"id": 1, "schema_version": 0, "op": "describe"})
    t1 = time.perf_counter()
    first, _ = exchange(
        process, request_base(samples_path, n) | {"id": 2, "op": "compute"}
    )
    t2 = time.perf_counter()
    second, _ = exchange(
        process, request_base(samples_path, n) | {"id": 3, "op": "compute"}
    )
    t3 = time.perf_counter()
    stop_engine(process)
    t4 = time.perf_counter()
    warm = start_engine(runtime, cache)
    exchange(warm, {"id": 4, "schema_version": 0, "op": "describe"})
    t5 = time.perf_counter()
    # A new process reads the compiled kernels that the first one cached.
    warm_reply, _ = exchange(
        warm, request_base(samples_path, n) | {"id": 5, "op": "compute"}
    )
    t6 = time.perf_counter()
    stop_engine(warm)
    return {
        "backend": describe["engine"]["backend"],
        "cold_start_s": t1 - t0,
        "warm_start_s": t5 - t4,
        "first_compute_s": t2 - t1,
        "second_compute_s": t3 - t2,
        "warm_first_compute_s": t6 - t5,
        "ok": first["ok"] and second["ok"] and warm_reply["ok"],
    }


def check_timing(runtime: Path, scratch: Path) -> dict:
    numpy_runtime = scratch / "runtime-numpy-timing"
    copy_runtime(runtime, numpy_runtime)
    shutil.rmtree(numpy_runtime / "Lib" / "site-packages" / "numba")
    results = {
        "numba_fixture": time_compute(
            runtime, scratch, 8000, scratch / "cache-t-nb-8k"
        ),
        "numba_1e6": time_compute(
            runtime, scratch, 1_000_000, scratch / "cache-t-nb-1m"
        ),
        "numpy_fixture": time_compute(
            numpy_runtime, scratch, 8000, scratch / "cache-t-np-8k"
        ),
        "numpy_1e6": time_compute(
            numpy_runtime, scratch, 1_000_000, scratch / "cache-t-np-1m"
        ),
    }
    passed = all(item["ok"] for item in results.values())
    passed = passed and results["numba_fixture"]["backend"] == "numba"
    passed = passed and results["numpy_fixture"]["backend"] == "numpy_fallback"
    return {"pass": passed, "timings": results}


def describe_runtime(runtime: Path, scratch: Path, cache_name: str) -> dict:
    process = start_engine(runtime, scratch / cache_name)
    try:
        reply, _ = exchange(process, {"id": 1, "schema_version": 0, "op": "describe"})
    finally:
        stop_engine(process)
    return reply["engine"]


def check_fallback(runtime: Path, scratch: Path) -> dict:
    missing = scratch / "runtime-no-numba"
    copy_runtime(runtime, missing)
    shutil.rmtree(missing / "Lib" / "site-packages" / "numba")
    missing_engine = describe_runtime(missing, scratch, "cache-no-numba")

    broken = scratch / "runtime-no-llvmlite-dll"
    copy_runtime(runtime, broken)
    dll = broken / "Lib" / "site-packages" / "llvmlite" / "binding" / "llvmlite.dll"
    dll.unlink()
    broken_engine = describe_runtime(broken, scratch, "cache-no-llvmlite")

    passed = (
        missing_engine["backend"] == "numpy_fallback"
        and bool(missing_engine["fallback_reason"])
        and broken_engine["backend"] == "numpy_fallback"
        and bool(broken_engine["fallback_reason"])
    )
    return {
        "pass": passed,
        "numba_missing": missing_engine,
        "llvmlite_dll_removed": broken_engine,
    }


def check_cancel(runtime: Path, scratch: Path) -> dict:
    n = 1_000_000
    samples_path = scratch / "work" / "cancel.f64"
    write_samples(
        samples_path, np().random.default_rng(1).standard_normal(n).astype("<f8")
    )
    cache = scratch / "cache-cancel"
    if cache.exists():
        shutil.rmtree(cache)
    process = start_engine(runtime, cache)
    held = False
    try:
        # The first request also imports SpecKit. That keeps the mapped
        # file open long enough to observe the hold on this machine.
        text = json.dumps(
            request_base(samples_path, n) | {"id": 2, "op": "compute"}
        ).encode()
        process.stdin.write(struct.pack("<I", len(text)) + text)
        process.stdin.flush()
        held_path = samples_path.with_suffix(".held")
        deadline = time.perf_counter() + 30
        while time.perf_counter() < deadline:
            if process.poll() is not None:
                break
            # Wait before probing. A rename can otherwise move the file
            # before the engine maps it.
            time.sleep(0.25)
            try:
                samples_path.rename(held_path)
                held_path.rename(samples_path)
            except OSError:
                held = True
                break
        process.kill()
        process.wait(timeout=30)
    finally:
        if process.poll() is None:
            process.kill()
    deleted = False
    try:
        samples_path.unlink()
        deleted = True
    except OSError:
        deleted = False

    fixture = scratch / "work" / "fixture-restart.f64"
    write_samples(fixture, fixture_samples())
    t0 = time.perf_counter()
    restart = start_engine(runtime, cache)
    try:
        reply, arrays = exchange(
            restart, request_base(fixture, 8000) | {"id": 3, "op": "compute"}
        )
    finally:
        stop_engine(restart)
    restart_s = time.perf_counter() - t0

    stdin_path = scratch / "work" / "stdin-close.f64"
    write_samples(stdin_path, fixture_samples())
    closer = start_engine(runtime, cache)
    exchange(closer, request_base(stdin_path, 8000) | {"id": 4, "op": "compute"})
    closer.stdin.close()
    close_rc = closer.wait(timeout=60)
    stdin_deleted = False
    try:
        stdin_path.unlink()
        stdin_deleted = True
    except OSError:
        stdin_deleted = False

    passed = (
        held
        and deleted
        and reply["ok"]
        and reply.get("plan_digest") == DIGEST
        and close_rc == 0
        and stdin_deleted
    )
    return {
        "pass": passed,
        "file_held_during_compute": held,
        "deleted_after_terminate": deleted,
        "restart_s": restart_s,
        "restart_digest": reply.get("plan_digest"),
        "stdin_close_exit": close_rc,
        "stdin_close_released_file": stdin_deleted,
        "restart_asd0": float(arrays["asd"][0]) if reply["ok"] else None,
    }


def check_licenses(runtime: Path, scratch: Path) -> dict:
    inventory_path = runtime / "licenses" / "inventory.json"
    inventory = json.loads(inventory_path.read_text(encoding="utf-8"))
    licenses = runtime / "licenses"
    speckit = list((licenses / "speckit-1.1.0").rglob("*"))
    names = {path.name for path in speckit if path.is_file()}
    size = sum(path.stat().st_size for path in runtime.rglob("*") if path.is_file())
    passed = (
        {"LICENSE", "NOTICE", "AUTHORS"} <= names
        and (licenses / "CPython-LICENSE.txt").exists()
        and inventory["cpython_license"] == "LICENSE.txt"
    )
    return {
        "pass": passed,
        "packages_with_no_license_file": inventory["packages_with_no_license_file"],
        "bundle_bytes": size,
        "speckit_license_names": sorted(names),
        "n_packages": len(inventory["packages"]),
    }


def check_removal(runtime: Path, scratch: Path) -> dict:
    cache_dirs = [
        scratch / "cache-user",
        scratch / "cache-iso",
        scratch / "cache-offline",
        scratch / "cache-readonly",
        scratch / "cache-cancel",
    ]
    snapshot = load_matplotlib_snapshot(scratch)
    set_readonly(runtime, False)
    if runtime.exists():
        shutil.rmtree(runtime)
    for path in scratch.glob("runtime-*"):
        if path.is_dir():
            shutil.rmtree(path)
    reloc = scratch / "copy path café"
    if reloc.exists():
        shutil.rmtree(reloc)
    for path in cache_dirs:
        if path.exists():
            shutil.rmtree(path)
    for path in scratch.glob("cache-*"):
        if path.is_dir():
            shutil.rmtree(path)

    leftovers, present_before = compare_matplotlib(snapshot, snapshot_matplotlib())
    zip_path = scratch / "engine-bundle.zip"
    passed = (not runtime.exists()) and zip_path.exists() and not leftovers
    return {
        "pass": passed,
        "runtime_removed": not runtime.exists(),
        "zip_left": zip_path.exists(),
        "matplotlib_leftovers": leftovers,
        "matplotlib_present_before": present_before,
        "matplotlib_snapshot": snapshot.get("taken"),
    }


def main() -> None:
    args = parse_args()
    scratch = args.scratch.resolve()
    runtime = (args.runtime or (scratch / "runtime")).resolve()
    selected = {item.strip() for item in args.checks.split(",") if item.strip()}
    reports = scratch / "reports"
    reports.mkdir(parents=True, exist_ok=True)
    if selected - {"9"} and not matplotlib_snapshot_file(scratch).is_file():
        write_matplotlib_snapshot(scratch)
    results = {}
    mapping = {
        "1": lambda: check_parity(runtime, scratch, args.reference),
        "2": lambda: check_isolation(runtime, scratch),
        "3": lambda: check_offline(runtime, scratch),
        "4": lambda: check_readonly_cache(runtime, scratch),
        "5": lambda: check_timing(runtime, scratch),
        "6": lambda: check_fallback(runtime, scratch),
        "7": lambda: check_cancel(runtime, scratch),
        "8": lambda: check_licenses(runtime, scratch),
        "9": lambda: check_removal(runtime, scratch),
    }
    for number in ("1", "2", "3", "4", "5", "6", "7", "8", "9"):
        if number not in selected:
            results[number] = {"pass": None, "status": "not run"}
            continue
        print(f"check {number} start", flush=True)
        results[number] = mapping[number]()
        status = "pass" if results[number]["pass"] else "fail"
        print(f"check {number} {status}", flush=True)
    (reports / "check-results.json").write_text(
        json.dumps(results, indent=2) + "\n", encoding="utf-8"
    )
    print(json.dumps(results, indent=2))
    failed = [
        number for number, result in results.items() if result.get("pass") is False
    ]
    if failed:
        raise SystemExit("failed checks: " + ", ".join(failed))


if __name__ == "__main__":
    main()
