"""Copy license files from the bundled interpreter into Resources/licenses."""

from __future__ import annotations

import importlib.metadata
import json
import shutil
import sys
from pathlib import Path

LICENSE_NAMES = (
    "LICENSE",
    "LICENSE.txt",
    "LICENSE.rst",
    "LICENSE.md",
    "LICENCE",
    "LICENCE.txt",
    "COPYING",
    "COPYING.txt",
    "NOTICE",
    "NOTICE.txt",
    "AUTHORS",
    "AUTHORS.txt",
)


def copy_file(src: Path, dest: Path) -> None:
    dest.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(src, dest)


def collect(python_root: Path, licenses_dir: Path) -> dict:
    licenses_dir.mkdir(parents=True, exist_ok=True)
    inventory = []
    missing = []

    cpython_license = python_root / "lib/python3.14/LICENSE.txt"
    if cpython_license.is_file():
        copy_file(cpython_license, licenses_dir / "CPython/LICENSE.txt")
        inventory.append(
            {
                "name": "CPython",
                "version": "3.14.2",
                "files": ["CPython/LICENSE.txt"],
            }
        )
    else:
        missing.append("CPython")

    seen = set()
    for dist in importlib.metadata.distributions():
        name = dist.metadata["Name"]
        key = name.lower()
        if key in seen:
            continue
        seen.add(key)
        files = []
        dist_path = Path(dist._path) if hasattr(dist, "_path") else None
        candidates = []
        if dist_path and dist_path.is_dir():
            candidates.append(dist_path)
            license_dir = dist_path / "licenses"
            if license_dir.is_dir():
                candidates.append(license_dir)
        # Wheel license files named in METADATA are stored under dist-info.
        for folder in candidates:
            for path in folder.rglob("*"):
                if path.is_file() and path.name.upper().startswith(
                    ("LICENSE", "LICENCE", "COPYING", "NOTICE", "AUTHORS")
                ):
                    rel = f"{name}/{path.name}"
                    # Keep nested license names unique.
                    if (licenses_dir / rel).exists():
                        rel = f"{name}/{path.relative_to(folder).as_posix().replace('/', '_')}"
                    copy_file(path, licenses_dir / rel)
                    files.append(rel)
        if name.lower() == "speckit":
            for extra in ("LICENSE", "NOTICE", "AUTHORS"):
                src = None
                if dist_path:
                    for option in (
                        dist_path / extra,
                        dist_path / "licenses" / extra,
                    ):
                        if option.is_file():
                            src = option
                            break
                if src:
                    rel = f"speckit/{extra}"
                    copy_file(src, licenses_dir / rel)
                    if rel not in files:
                        files.append(rel)
        if files:
            inventory.append(
                {"name": name, "version": dist.version, "files": sorted(set(files))}
            )
        else:
            missing.append(f"{name}=={dist.version}")

    report = {
        "inventory": inventory,
        "missing_license_file": missing,
    }
    (licenses_dir / "inventory.json").write_text(
        json.dumps(report, indent=2) + "\n", encoding="utf-8"
    )
    lines = ["Package license inventory", ""]
    for item in inventory:
        lines.append(f"{item['name']} {item['version']}")
        for filename in item["files"]:
            lines.append(f"  {filename}")
    lines.append("")
    lines.append("Packages with no license file:")
    if missing:
        lines.extend(f"  {name}" for name in missing)
    else:
        lines.append("  none")
    (licenses_dir / "inventory.txt").write_text(
        "\n".join(lines) + "\n", encoding="utf-8"
    )
    return report


def main() -> int:
    python_root = Path(sys.argv[1])
    licenses_dir = Path(sys.argv[2])
    report = collect(python_root, licenses_dir)
    print(json.dumps({"missing_license_file": report["missing_license_file"]}))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
