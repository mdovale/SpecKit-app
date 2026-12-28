"""Assemble a relocatable Windows engine bundle from pinned artifacts.

The bundle holds the python.org embeddable CPython, the pinned wheels, the
SpecKit wheel, and the Visual C++ runtime files that the process loads.
A tool interpreter may download and unpack. The bundle interpreter is the
embeddable CPython only.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import shutil
import subprocess
import sys
import urllib.request
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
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
    """Copy the pinned files that Microsoft allows an app to redistribute."""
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
        # SpecKit stores LICENSE, NOTICE and AUTHORS under dist-info/licenses.
        record = {"package": name, "license_files": files}
        packages.append(record)
        if not files:
            missing.append(name)

    extra = []
    for label, path in (
        ("numpy-openblas", site / "numpy.libs"),
        ("scipy-openblas", site / "scipy.libs"),
        ("llvmlite-msvcp", site / "llvmlite.libs"),
    ):
        if path.exists():
            extra.append({"component": label, "license_files": []})

    inventory = {
        "cpython_license": "LICENSE.txt" if cpython_license.exists() else None,
        "packages": packages,
        "packages_with_no_license_file": missing,
        "native_components_with_no_license_file": extra,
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


def bundle_size(runtime: Path) -> int:
    return sum(path.stat().st_size for path in runtime.rglob("*") if path.is_file())


def zip_bundle(runtime: Path, dest: Path) -> None:
    if dest.exists():
        dest.unlink()
    with zipfile.ZipFile(dest, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        for path in runtime.rglob("*"):
            if path.is_file():
                archive.write(path, Path("runtime") / path.relative_to(runtime))


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scratch", required=True, type=Path)
    parser.add_argument("--engine", required=True, type=Path)
    parser.add_argument("--speckit-wheel", required=True, type=Path)
    parser.add_argument("--cache", type=Path)
    parser.add_argument("--redist-dir", required=True, type=Path)
    parser.add_argument("--tool-python", default="")
    return parser.parse_args()


def main() -> None:
    args = parse_args()
    scratch = args.scratch.resolve()
    scratch.mkdir(parents=True, exist_ok=True)
    cache = (args.cache or (scratch / "cache")).resolve()
    cache.mkdir(parents=True, exist_ok=True)
    runtime = scratch / "runtime"
    if runtime.exists():
        shutil.rmtree(runtime)

    tool_python = args.tool_python or find_tool_python()
    python_zip = ensure_python_zip(cache)
    wheels = ensure_wheels(cache, args.speckit_wheel.resolve(), tool_python)

    runtime.mkdir(parents=True)
    with zipfile.ZipFile(python_zip) as archive:
        archive.extractall(runtime)
    (runtime / "python314._pth").write_text(PTH_TEXT, encoding="utf-8")

    site = runtime / "Lib" / "site-packages"
    site.mkdir(parents=True)
    wheel_hashes = {}
    for wheel in wheels:
        extract_wheel(wheel, site)
        wheel_hashes[wheel.name] = sha256_file(wheel)

    engine_dir = runtime / "engine"
    engine_dir.mkdir()
    engine_src = args.engine.resolve()
    if engine_src.is_dir():
        engine_src = engine_src / "spike_engine.py"
    shutil.copy2(engine_src, engine_dir / "spike_engine.py")

    runtime_dlls = copy_runtime_dlls(runtime, args.redist_dir)

    inventory = write_inventory(runtime, scratch / "reports")
    size = bundle_size(runtime)
    zip_path = scratch / "engine-bundle.zip"
    zip_bundle(runtime, zip_path)

    manifest = {
        "python": HASHES["python"],
        "python_zip_sha256": sha256_file(python_zip),
        "speckit_wheel_sha256": HASHES["speckit"]["sha256"],
        "wheels": wheel_hashes,
        "runtime_dlls": runtime_dlls,
        "bundle_bytes": size,
        "zip_bytes": zip_path.stat().st_size,
        "zip_sha256": sha256_file(zip_path),
        "packages_with_no_license_file": inventory["packages_with_no_license_file"],
    }
    (scratch / "reports").mkdir(exist_ok=True)
    (scratch / "reports" / "build-manifest.json").write_text(
        json.dumps(manifest, indent=2) + "\n", encoding="utf-8"
    )
    print(json.dumps(manifest, indent=2))


if __name__ == "__main__":
    main()
