"""Build the Windows engine bundle, the host DLL, and the unpackaged app.

The wheel path is an argument. Every downloaded artifact is checked against
hashes.json. speckit_engine.py is copied; it is not edited.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import urllib.request
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
HASHES = json.loads((HERE / "hashes.json").read_text(encoding="utf-8"))
RUNTIME_DLLS = HASHES["visual_cpp_redist"]["files"]
PTH_TEXT = "python314.zip\n.\nLib\\site-packages\nengine\n#import site\n"


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def require_hash(path: Path, expected: str) -> str:
    actual = sha256_file(path)
    if actual != expected:
        raise SystemExit(f"hash mismatch for {path.name}: {actual} != {expected}")
    return actual


def download(url: str, dest: Path) -> None:
    dest.parent.mkdir(parents=True, exist_ok=True)
    tmp = dest.with_suffix(dest.suffix + ".part")
    urllib.request.urlretrieve(url, tmp)
    tmp.replace(dest)


def find_tool_python() -> str:
    if sys.version_info >= (3, 13):
        return sys.executable
    for candidate in ("py", "python"):
        path = shutil.which(candidate)
        if path:
            return path
    raise SystemExit("need a tool Python to download wheels")


def ensure_python_zip(cache: Path) -> Path:
    info = HASHES["python"]
    dest = cache / info["filename"]
    if not dest.exists():
        print(f"download {info['url']}")
        download(info["url"], dest)
    require_hash(dest, info["sha256"])
    return dest


def ensure_wheels(cache: Path, speckit_wheel: Path, tool_python: str) -> list[Path]:
    wheels_dir = cache / "wheels"
    wheels_dir.mkdir(parents=True, exist_ok=True)
    require_hash(speckit_wheel, HASHES["speckit"]["sha256"])
    speckit_dest = wheels_dir / HASHES["speckit"]["filename"]
    if speckit_wheel.resolve() != speckit_dest.resolve():
        shutil.copy2(speckit_wheel, speckit_dest)
    require_hash(speckit_dest, HASHES["speckit"]["sha256"])

    missing = [
        name
        for name, digest in HASHES["wheels"].items()
        if not (wheels_dir / name).exists() or sha256_file(wheels_dir / name) != digest
    ]
    if missing:
        pins = [
            "numpy==2.4.6",
            "scipy==1.18.0",
            "matplotlib==3.10.8",
            "numba==0.68.1",
            "llvmlite==0.50.0",
        ]
        command = [
            tool_python,
            "-m",
            "pip",
            "download",
            "--dest",
            str(wheels_dir),
            "--platform",
            "win_amd64",
            "--python-version",
            "314",
            "--implementation",
            "cp",
            "--abi",
            "cp314",
            "--only-binary=:all:",
            *pins,
        ]
        print("download wheels", " ".join(missing))
        subprocess.run(command, check=True)

    paths = [speckit_dest]
    for name, digest in HASHES["wheels"].items():
        path = wheels_dir / name
        if not path.exists():
            raise SystemExit(
                f"pinned wheel has no cp314 win_amd64 build or download failed: {name}"
            )
        require_hash(path, digest)
        paths.append(path)
    return paths


def extract_wheel(wheel: Path, site: Path) -> None:
    with zipfile.ZipFile(wheel) as archive:
        for info in archive.infolist():
            name = info.filename.replace("\\", "/")
            if name.endswith("/"):
                continue
            if ".data/" in name:
                continue
            archive.extract(info, site)


def copy_runtime_dlls(runtime: Path, redist_dir: Path) -> list[dict]:
    copied = []
    for name, digest in RUNTIME_DLLS.items():
        found = sorted(redist_dir.glob(f"Microsoft.VC*/{name}"))
        if len(found) != 1:
            raise SystemExit(f"expected one {name} under {redist_dir}: {found}")
        require_hash(found[0], digest)
        shutil.copy2(found[0], runtime / name)
        copied.append({"name": name, "sha256": digest})
    return copied


def license_files(root: Path) -> list[Path]:
    found = []
    for path in root.rglob("*"):
        if not path.is_file():
            continue
        upper = path.name.upper()
        if any(token in upper for token in ("LICENSE", "NOTICE", "AUTHORS", "COPYING")):
            found.append(path)
    return found


def write_inventory(runtime: Path, report_dir: Path) -> dict:
    site = runtime / "Lib" / "site-packages"
    licenses_dir = runtime / "licenses"
    if licenses_dir.exists():
        shutil.rmtree(licenses_dir)
    licenses_dir.mkdir()

    cpython_license = runtime / "LICENSE.txt"
    if cpython_license.exists():
        shutil.copy2(cpython_license, licenses_dir / "CPython-LICENSE.txt")

    packages = []
    missing = []
    for dist in sorted(site.glob("*.dist-info")):
        name = dist.name[: -len(".dist-info")]
        files = []
        for path in license_files(dist):
            relative = path.relative_to(dist)
            target = licenses_dir / name / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(path, target)
            files.append(str(relative).replace("\\", "/"))
        packages.append({"package": name, "license_files": files})
        if not files:
            missing.append(name)

    inventory = {
        "cpython_license": "LICENSE.txt" if cpython_license.exists() else None,
        "packages": packages,
        "packages_with_no_license_file": missing,
        "runtime_dlls_with_no_license_file": list(RUNTIME_DLLS),
    }
    report_dir.mkdir(parents=True, exist_ok=True)
    (report_dir / "license-inventory.json").write_text(
        json.dumps(inventory, indent=2) + "\n", encoding="utf-8"
    )
    (licenses_dir / "inventory.json").write_text(
        json.dumps(inventory, indent=2) + "\n", encoding="utf-8"
    )
    return inventory


def bundle_engine(
    scratch: Path, cache: Path, speckit_wheel: Path, redist_dir: Path, tool_python: str
) -> Path:
    runtime = scratch / "runtime"
    if runtime.exists():
        shutil.rmtree(runtime)
    python_zip = ensure_python_zip(cache)
    wheels = ensure_wheels(cache, speckit_wheel.resolve(), tool_python)
    runtime.mkdir(parents=True)
    with zipfile.ZipFile(python_zip) as archive:
        archive.extractall(runtime)
    (runtime / "python314._pth").write_text(PTH_TEXT, encoding="utf-8")
    site = runtime / "Lib" / "site-packages"
    site.mkdir(parents=True)
    for wheel in wheels:
        extract_wheel(wheel, site)
    engine_dir = runtime / "engine"
    engine_dir.mkdir()
    shutil.copy2(
        ROOT / "engine" / "speckit_engine.py", engine_dir / "speckit_engine.py"
    )
    copy_runtime_dlls(runtime, redist_dir)
    write_inventory(runtime, scratch / "reports")
    return runtime


def cargo_build(scratch: Path) -> Path:
    env = os.environ.copy()
    cargo_bin = Path.home() / ".cargo" / "bin"
    env["PATH"] = str(cargo_bin) + os.pathsep + env.get("PATH", "")
    env["CARGO_TARGET_DIR"] = str(scratch / "cargo-target")
    # Windows looks a program up in this process's PATH, not in env.
    cargo = shutil.which("cargo", path=env["PATH"])
    if cargo is None:
        raise SystemExit("cargo was not found on PATH or in ~/.cargo/bin")
    subprocess.run(
        [cargo, "build", "--release", "-p", "speckit-capi"],
        cwd=ROOT,
        env=env,
        check=True,
    )
    dll = scratch / "cargo-target" / "release" / "speckit_host_c.dll"
    if not dll.is_file():
        raise SystemExit(f"missing {dll}")
    return dll


def dotnet_publish(scratch: Path, host_dll: Path, runtime: Path) -> Path:
    publish = scratch / "publish"
    if publish.exists():
        shutil.rmtree(publish)
    env = os.environ.copy()
    subprocess.run(
        [
            "dotnet",
            "publish",
            str(HERE / "src" / "SpecKit.App" / "SpecKit.App.csproj"),
            "-c",
            "Release",
            "-r",
            "win-x64",
            "--self-contained",
            "true",
            "-o",
            str(publish),
        ],
        check=True,
        env=env,
    )
    subprocess.run(
        [
            "dotnet",
            "publish",
            str(HERE / "src" / "SpecKit.Check" / "SpecKit.Check.csproj"),
            "-c",
            "Release",
            "-r",
            "win-x64",
            "--self-contained",
            "true",
            "-o",
            str(publish),
        ],
        check=True,
        env=env,
    )
    # SpecKit.pri holds the compiled window. Without it the app exits at start.
    if not (publish / "SpecKit.pri").is_file():
        raise SystemExit(f"publish left out {publish / 'SpecKit.pri'}")
    shutil.copy2(host_dll, publish / "speckit_host_c.dll")
    dest_runtime = publish / "runtime"
    if dest_runtime.exists():
        shutil.rmtree(dest_runtime)
    shutil.copytree(runtime, dest_runtime)
    return publish


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scratch", required=True, type=Path)
    parser.add_argument("--speckit-wheel", required=True, type=Path)
    parser.add_argument("--redist-dir", required=True, type=Path)
    parser.add_argument("--cache", type=Path)
    parser.add_argument("--tool-python", default="")
    parser.add_argument("--skip-engine", action="store_true")
    return parser.parse_args()


def main() -> None:
    args = parse_args()
    scratch = args.scratch.resolve()
    scratch.mkdir(parents=True, exist_ok=True)
    cache = (args.cache or (scratch / "cache")).resolve()
    cache.mkdir(parents=True, exist_ok=True)
    tool_python = args.tool_python or find_tool_python()
    runtime = scratch / "runtime"
    if not args.skip_engine or not (runtime / "python.exe").is_file():
        runtime = bundle_engine(
            scratch, cache, args.speckit_wheel, args.redist_dir, tool_python
        )
    host_dll = cargo_build(scratch)
    publish = dotnet_publish(scratch, host_dll, runtime)
    size = sum(path.stat().st_size for path in publish.rglob("*") if path.is_file())
    manifest = {
        "publish": str(publish),
        "publish_bytes": size,
        "host_dll_sha256": sha256_file(host_dll),
        "speckit_wheel_sha256": HASHES["speckit"]["sha256"],
        "exe": str(publish / "SpecKit.exe"),
    }
    (scratch / "reports").mkdir(exist_ok=True)
    (scratch / "reports" / "build-manifest.json").write_text(
        json.dumps(manifest, indent=2) + "\n", encoding="utf-8"
    )
    print(json.dumps(manifest, indent=2))


if __name__ == "__main__":
    main()
