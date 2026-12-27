"""Check that a session archive written by spike-host opens with NumPy.

Creates .npy and .npz fixtures in a temporary directory, writes a
.speckitsession with the Rust example, then opens that archive with
zipfile and numpy.load. Array values must match bit for bit.
"""

from __future__ import annotations

import io
import os
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

import numpy as np


ROOT = Path(__file__).resolve().parents[2]
HOST = Path(__file__).resolve().parents[1]


def write_fixtures(directory: Path) -> None:
    values = np.array([1.0, -0.0, np.nextafter(1.0, 2.0), 42.5], dtype="<f8")
    np.save(directory / "values.npy", values)
    be = np.array([[1.0, 2.0], [3.0, 4.0]], dtype=">f4")
    np.savez(directory / "pair.npz", left=values, right=be)
    loaded = np.load(directory / "values.npy")
    if loaded.tobytes() != values.tobytes():
        raise SystemExit("numpy.save/load did not keep the fixture bits")
    with np.load(directory / "pair.npz") as archive:
        if archive["left"].tobytes() != values.tobytes():
            raise SystemExit("npz fixture left array changed bits")


def build_example() -> Path:
    env = os.environ.copy()
    env["PATH"] = str(Path.home() / ".cargo" / "bin") + os.pathsep + env.get("PATH", "")
    env["CARGO_TARGET_DIR"] = "/private/tmp/speckit-app-spikes/target-host"
    subprocess.run(
        ["cargo", "build", "-p", "spike-host", "--example", "write_session", "--offline"],
        cwd=ROOT,
        env=env,
        check=True,
    )
    return Path(env["CARGO_TARGET_DIR"]) / "debug" / "examples" / "write_session"


def check_archive(path: Path) -> None:
    expected = np.array(
        [1.0, -0.0, np.nextafter(1.0, 2.0), 42.5],
        dtype="<f8",
    )
    with zipfile.ZipFile(path) as archive:
        names = set(archive.namelist())
        needed = {
            "session.json",
            "sources/src-1/record.bin",
            "results/an-1/asd.npy",
        }
        missing = needed - names
        if missing:
            raise SystemExit(f"archive is missing members: {sorted(missing)}")
        payload = archive.read("results/an-1/asd.npy")
    loaded = np.load(io.BytesIO(payload))
    if loaded.dtype != np.dtype("<f8"):
        raise SystemExit(f"cached array dtype is {loaded.dtype}, expected <f8")
    if loaded.shape != expected.shape:
        raise SystemExit(f"cached array shape is {loaded.shape}, expected {expected.shape}")
    if loaded.tobytes() != expected.tobytes():
        raise SystemExit("cached array bits do not match the values written by the example")
    if loaded.tobytes() != np.array(
        [1.0, -0.0, np.nextafter(1.0, 2.0), 42.5], dtype="<f8"
    ).tobytes():
        raise SystemExit("numpy.load did not preserve signed zero and the next float64")


def main() -> int:
    with tempfile.TemporaryDirectory() as tmp:
        tmp_path = Path(tmp)
        write_fixtures(tmp_path)
        example = build_example()
        archive = tmp_path / "roundtrip.speckitsession"
        subprocess.run([str(example), str(archive)], check=True)
        check_archive(archive)
        # The fixtures stay in the temporary directory and are not committed.
        if not (tmp_path / "values.npy").is_file():
            raise SystemExit("fixture .npy was not created")
        if not (tmp_path / "pair.npz").is_file():
            raise SystemExit("fixture .npz was not created")
    print("numpy interop passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
