"""Create, replay and export one session through the host."""

from __future__ import annotations

import os
import subprocess
import sys
import wave
from pathlib import Path

import numpy as np
import pytest
import speckit

speckit_host = pytest.importorskip("speckit_host")

from speckit_session import (
    SessionError,
    create_session,
    export_session,
    replay_session,
)

WHEEL_SHA256 = "c01b6d41f127c5d953419dd6075bcd0a79fa6789168c26df1db0cf7f1dc0d42a"
SETTINGS = {
    "Jdes": 40,
    "Kdes": 10,
    "win": "kaiser",
    "psll": 200,
    "order": 0,
    "olap": 0.5,
    "scheduler": "vectorized_ltf",
}


@pytest.fixture
def record(tmp_path) -> Path:
    path = tmp_path / "record.npy"
    np.save(path, np.random.default_rng(0).standard_normal(8000))
    return path


def test_create_replay_and_export(tmp_path, record):
    session = tmp_path / "record.speckitsession"
    document = speckit_host.Document()
    create_session(
        document,
        record,
        session,
        storage="embedded",
        wheel_sha256=WHEEL_SHA256,
        sample_rate_hz=20.0,
        unit="V",
        settings=SETTINGS,
    )
    opened = speckit_host.Document()
    result = replay_session(opened, session, wheel_sha256=WHEEL_SHA256)
    assert result["status"] == "verified"
    assert len(result["comparison"]) == 9
    for row in result["comparison"]:
        assert row["absolute_error"] == 0, row
        assert row["nan_positions_match"] and row["lengths_match"], row
    png = tmp_path / "figure.png"
    export_session(opened, "png", png)
    assert png.is_file()
    svg = tmp_path / "figure.svg"
    export_session(opened, "svg", svg)
    pdf = tmp_path / "figure.pdf"
    export_session(opened, "pdf", pdf)
    script = tmp_path / "replay.py"
    export_session(opened, "script", script)
    arrays = tmp_path / "arrays.npz"
    export_session(opened, "npz", arrays)
    loaded = np.load(arrays)
    assert "asd" in loaded.files


def text_table(values, delimiter: str) -> str:
    """Return a two-column table with a header row."""
    rows = [f"{i}{delimiter}{value!r}" for i, value in enumerate(values.tolist())]
    return "\n".join([f"n{delimiter}x", *rows]) + "\n"


def write_record(path: Path, values: np.ndarray) -> str | None:
    """Write ``values`` in the format of ``path`` and return the channel."""
    if path.suffix == ".npy":
        np.save(path, values)
        return None
    if path.suffix == ".npz":
        np.savez(path, x=values, other=values[::-1])
        return "x"
    path.write_text(text_table(values, "," if path.suffix == ".csv" else "\t"))
    return "x"


@pytest.mark.parametrize("storage", ["embedded", "linked"])
def test_exported_wav_script_uses_raw_integers(tmp_path, storage):
    counts = np.random.default_rng(2).integers(-20000, 20000, 4000, dtype="<i2")
    source = tmp_path / "record.wav"
    with wave.open(str(source), "wb") as out:
        out.setnchannels(1)
        out.setsampwidth(2)
        out.setframerate(20)
        out.writeframes(counts.tobytes())
    session = tmp_path / "record.speckitsession"
    create_session(
        speckit_host.Document(),
        source,
        session,
        storage=storage,
        wheel_sha256=WHEEL_SHA256,
        unit="V",
        gain=1e-4,
        offset=0.25,
        start=8,
        stop=3900,
        settings=SETTINGS,
    )
    opened = speckit_host.Document()
    replayed = replay_session(
        opened, session, wheel_sha256=WHEEL_SHA256, source_path=source
    )
    assert replayed["status"] == "verified"

    script = export_session(opened, "script", tmp_path / "script.py")
    arrays = run_script(script, source, tmp_path / "out")
    volts = 1e-4 * counts.astype(float) + 0.25
    assert_matches_speckit(arrays, volts[8:3900])


def run_script(script: Path, source: Path, out_dir: Path):
    """Run an exported script in a new process and return its arrays."""
    search = [str(Path(speckit_host.__file__).parent), os.environ.get("PYTHONPATH", "")]
    ran = subprocess.run(
        [sys.executable, script, source, "--out-dir", out_dir],
        env=os.environ | {"PYTHONPATH": os.pathsep.join(search)},
        capture_output=True,
        text=True,
        check=False,
    )
    assert ran.returncode == 0, ran.stderr
    return np.load(out_dir / "arrays.npz")


def assert_matches_speckit(arrays, samples: np.ndarray) -> None:
    """Compare script arrays with SpecKit on the same samples at 20 Hz."""
    direct = speckit.compute_spectrum(samples, fs=20.0, **SETTINGS)
    for name in ("f", "asd", "asd_dev", "asd_emp_dev", "nu", "K"):
        expected = np.asarray(getattr(direct, name), dtype=float)
        np.testing.assert_allclose(
            arrays[name], expected, rtol=1e-9, atol=1e-11, err_msg=name
        )


@pytest.mark.parametrize("suffix", [".npy", ".npz", ".csv", ".tsv"])
@pytest.mark.parametrize("storage", ["embedded", "linked"])
def test_exported_script_matches_direct_speckit(tmp_path, suffix, storage):
    values = np.random.default_rng(1).standard_normal(4000)
    values[1000] = np.nan
    source = tmp_path / f"record{suffix}"
    channel = write_record(source, values)
    session = tmp_path / "record.speckitsession"
    create_session(
        speckit_host.Document(),
        source,
        session,
        storage=storage,
        wheel_sha256=WHEEL_SHA256,
        channel=channel,
        sample_rate_hz=20.0,
        unit="V",
        gain=2.0,
        offset=0.25,
        repairs=[{"kind": "interpolate_nonfinite"}],
        start=8,
        stop=3900,
        settings=SETTINGS,
    )
    opened = speckit_host.Document()
    replayed = replay_session(
        opened, session, wheel_sha256=WHEEL_SHA256, source_path=source
    )
    assert replayed["status"] == "verified"

    script = export_session(opened, "script", tmp_path / "script.py")
    arrays = run_script(script, source, tmp_path / "out")
    clean = 2.0 * values + 0.25
    clean[1000] = (clean[999] + clean[1001]) / 2
    assert_matches_speckit(arrays, clean[8:3900])
    for fmt in ("png", "svg", "pdf"):
        app = export_session(opened, fmt, tmp_path / f"app.{fmt}")
        assert app.read_bytes() == (tmp_path / "out" / f"figure.{fmt}").read_bytes()


def test_changed_linked_source_is_refused(tmp_path, record):
    session = tmp_path / "record.speckitsession"
    create_session(
        speckit_host.Document(),
        record,
        session,
        storage="linked",
        wheel_sha256=WHEEL_SHA256,
        sample_rate_hz=20.0,
        settings=SETTINGS,
    )
    changed = bytearray(record.read_bytes())
    changed[-1] ^= 1
    record.write_bytes(changed)
    with pytest.raises(SessionError, match="checksum"):
        replay_session(
            speckit_host.Document(),
            session,
            wheel_sha256=WHEEL_SHA256,
            source_path=record,
        )
