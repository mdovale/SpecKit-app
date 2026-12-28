"""Create, replay and export one session through the host."""

from __future__ import annotations

import os
import subprocess
import sys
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
    search = [str(Path(speckit_host.__file__).parent), os.environ.get("PYTHONPATH", "")]
    ran = subprocess.run(
        [sys.executable, script, source, "--out-dir", tmp_path / "out"],
        env=os.environ | {"PYTHONPATH": os.pathsep.join(search)},
        capture_output=True,
        text=True,
        check=False,
    )
    assert ran.returncode == 0, ran.stderr

    clean = 2.0 * values + 0.25
    clean[1000] = (clean[999] + clean[1001]) / 2
    direct = speckit.compute_spectrum(clean[8:3900], fs=20.0, **SETTINGS)
    arrays = np.load(tmp_path / "out" / "arrays.npz")
    for name in ("f", "asd", "asd_dev", "asd_emp_dev", "nu", "K"):
        expected = np.asarray(getattr(direct, name), dtype=float)
        np.testing.assert_allclose(
            arrays[name], expected, rtol=1e-9, atol=1e-11, err_msg=name
        )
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
