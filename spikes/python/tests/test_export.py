"""The exported script rebuilds the arrays and the default figure."""

from __future__ import annotations

import os
import subprocess
import sys
from pathlib import Path

import numpy as np
import pytest
from conftest import LIB, PIN314, PIN314NP, SETTINGS, WHEEL, WHEEL_SHA256
from helpers import assert_exact_arrays
from test_session import write_fixture

from spike_session import export_script, render_arrays, write_session


def run_export(script: Path, data: Path, out_dir: Path, python: Path, extra=None):
    env = os.environ.copy()
    env["PYTHONPATH"] = os.pathsep.join([str(LIB), env.get("PYTHONPATH", "")]).rstrip(
        os.pathsep
    )
    command = [
        str(python),
        str(script),
        str(data),
        "--out-dir",
        str(out_dir),
        "--wheel",
        str(WHEEL),
    ]
    if extra:
        command.extend(extra)
    return subprocess.run(
        command,
        cwd=out_dir,
        env=env,
        capture_output=True,
        text=True,
        check=False,
    )


def test_exported_script_matches_session_and_direct_render(
    tmp_path, fixture_npy, layout, font_path
):
    session = tmp_path / "export.speckitsession"
    written = write_fixture(session, fixture_npy, layout)
    script = tmp_path / "replay_export.py"
    export_script(session, script)
    source = script.read_text()
    assert "spike_engine" not in source
    assert ".speckitsession" not in source
    assert "speckit.numba_status()" in source
    assert "core._NUMBA_ENABLED" not in source
    assert "TIME_COLUMN" in source
    assert "SAMPLE_INTERVAL_S" in source
    assert "START_TIME" in source
    assert "import csv" not in source
    assert "import io" in source
    unrelated = tmp_path / "unrelated"
    unrelated.mkdir()
    data_copy = unrelated / "record.npy"
    data_copy.write_bytes(fixture_npy.read_bytes())
    result = run_export(script, data_copy, unrelated, Path(sys.executable))
    assert result.returncode == 0, result.stderr
    loaded = dict(np.load(unrelated / "arrays.npz"))
    assert_exact_arrays(loaded, written["arrays"])
    fonts = {"body": font_path.read_bytes()}
    direct = render_arrays(layout, written["arrays"], fonts, written["metadata"])
    assert (unrelated / "figure.png").read_bytes() == direct["png"]
    assert (unrelated / "figure.svg").read_text() == direct["svg"]
    assert (unrelated / "figure.pdf").read_bytes() == direct["pdf"]


def test_exported_script_runs_in_both_environments(tmp_path, fixture_npy, layout):
    session = tmp_path / "export.speckitsession"
    written = write_fixture(session, fixture_npy, layout)
    script = tmp_path / "replay_export.py"
    export_script(session, script)
    for python in (PIN314, PIN314NP):
        out_dir = tmp_path / python.parent.parent.name
        out_dir.mkdir()
        result = run_export(script, fixture_npy, out_dir, python)
        assert result.returncode == 0, result.stderr + result.stdout
        loaded = dict(np.load(out_dir / "arrays.npz"))
        if python == Path(sys.executable):
            assert_exact_arrays(loaded, written["arrays"])
        else:
            from helpers import assert_parity_arrays

            worst = assert_parity_arrays(loaded, written["arrays"])
            print("export cross-environment worst bin", worst)


def test_missing_renderer_still_writes_arrays(tmp_path, fixture_npy, layout):
    session = tmp_path / "export.speckitsession"
    write_fixture(session, fixture_npy, layout)
    script = tmp_path / "replay_export.py"
    export_script(session, script)
    out_dir = tmp_path / "no-renderer"
    out_dir.mkdir()
    env = os.environ.copy()
    env["PYTHONPATH"] = ""
    result = subprocess.run(
        [
            sys.executable,
            str(script),
            str(fixture_npy),
            "--out-dir",
            str(out_dir),
            "--wheel",
            str(WHEEL),
        ],
        cwd=out_dir,
        env=env,
        capture_output=True,
        text=True,
        check=False,
    )
    assert result.returncode != 0
    assert (out_dir / "arrays.npz").is_file()
    text = (result.stdout + result.stderr).lower()
    assert "no figure was written" in text


def test_hostile_session_strings_cannot_inject(tmp_path, fixture_npy, layout):
    session = tmp_path / "hostile.speckitsession"
    payload = 'V"); raise RuntimeError("injected"); #'
    write_fixture(
        session,
        fixture_npy,
        layout,
        unit=payload,
        selection_name='all\nimport os\nos.system("echo INJECTED")\n',
    )
    script = tmp_path / "replay_export.py"
    export_script(session, script)
    source = script.read_text()
    compile(source, str(script), "exec")
    hostile_name = 'all\nimport os\nos.system("echo INJECTED")\n'
    assert f"SELECTION_NAME = {hostile_name!r}" in source
    assert f"UNIT = {payload!r}" in source
    out_dir = tmp_path / "hostile-out"
    out_dir.mkdir()
    result = run_export(script, fixture_npy, out_dir, Path(sys.executable))
    assert "INJECTED" not in result.stdout.splitlines()
    assert "INJECTED" not in result.stderr.splitlines()
    assert 'RuntimeError("injected")' not in result.stderr
    assert result.returncode == 0, result.stderr


def _write_format_session(tmp_path, layout, source: Path, **changes):
    session = tmp_path / f"{source.suffix[1:]}.speckitsession"
    request = {
        "sample_rate_hz": 20.0,
        "unit": "V",
        "channel": None,
        "settings": SETTINGS,
        "uncertainty": {"kind": "analytic", "sigma": 1},
        "layout": layout,
        "wheel_path": WHEEL,
        "wheel_sha256": WHEEL_SHA256,
        "stop": 8000,
    }
    request.update(changes)
    written = write_session(session, source, **request)
    return session, written


def _run_exported(tmp_path, session, source: Path, written):
    script = tmp_path / "replay_export.py"
    export_script(session, script)
    text = script.read_text()
    assert "spike_loaders" not in text
    assert "spike_engine" not in text
    out_dir = tmp_path / "export-out"
    out_dir.mkdir()
    result = run_export(script, source, out_dir, Path(sys.executable))
    assert result.returncode == 0, result.stderr
    loaded = dict(np.load(out_dir / "arrays.npz"))
    assert_exact_arrays(loaded, written["arrays"])
    return script


def test_exported_npy_script_matches_session(tmp_path, layout):
    left = np.arange(8000, dtype=np.float64)
    right = left + 1000.0
    source = tmp_path / "record.npy"
    np.save(source, np.column_stack((left, right)))
    session, written = _write_format_session(tmp_path, layout, source, channel="1")
    _run_exported(tmp_path, session, source, written)


def test_exported_npz_script_matches_session(tmp_path, layout):
    left = np.arange(8000, dtype=np.float64)
    right = left + 1000.0
    grid = np.column_stack((left + 2000.0, left + 3000.0))
    source = tmp_path / "record.npz"
    np.savez(source, left=left, right=right, grid=grid)
    session, written = _write_format_session(tmp_path, layout, source, channel="grid/1")
    _run_exported(tmp_path, session, source, written)


def test_write_session_stores_the_inspected_npz_name(tmp_path, layout):
    import json

    import spike_python

    values = np.arange(8000, dtype=np.float64)
    source = tmp_path / "record.npz"
    np.savez(source, record=values)
    session, _written = _write_format_session(
        tmp_path, layout, source, channel="record.npy"
    )
    text, _, _ = spike_python.read_session(
        session.read_bytes(), 64 * 1024 * 1024, 128 * 1024 * 1024
    )
    assert json.loads(text)["signals"][0]["channel"] == "record"
    _run_exported(tmp_path, session, source, _written)


def test_write_session_refuses_an_unknown_channel(tmp_path, fixture_npy, layout):
    with pytest.raises(ValueError, match="channel"):
        _write_format_session(tmp_path, layout, fixture_npy, channel="nope")


def _table_source(path: Path, delimiter: str) -> Path:
    times = np.arange(8000, dtype=np.float64) * 0.05
    first = np.arange(8000, dtype=np.float64)
    second = first + 1000.0
    lines = [delimiter.join(("t", "a", "b"))]
    for t, a, b in zip(times, first, second):
        lines.append(delimiter.join((repr(float(t)), repr(float(a)), repr(float(b)))))
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return path


def test_exported_csv_script_matches_session(tmp_path, layout):
    source = _table_source(tmp_path / "record.csv", ",")
    session, written = _write_format_session(
        tmp_path,
        layout,
        source,
        channel="b",
        time_column="t",
        sample_rate_hz=None,
    )
    script = _run_exported(tmp_path, session, source, written)
    text = script.read_text()
    assert "import csv" in text
    assert "import io" in text
    assert f"CHANNEL = {'b'!r}" in text


def test_exported_tsv_script_matches_session(tmp_path, layout):
    source = _table_source(tmp_path / "record.tsv", "\t")
    session, written = _write_format_session(
        tmp_path,
        layout,
        source,
        channel="b",
        time_column="t",
        sample_rate_hz=None,
    )
    script = _run_exported(tmp_path, session, source, written)
    assert f"CHANNEL = {'b'!r}" in script.read_text()


def test_exported_wav_script_matches_session(tmp_path, layout):
    import struct

    left = np.arange(8000, dtype=np.int16) - 4000
    right = left + 1000
    payload = np.column_stack((left, right)).astype("<i2").tobytes()
    fmt = struct.pack("<HHIIHH", 1, 2, 20, 80, 4, 16)
    body = b"WAVE" + b"fmt " + struct.pack("<I", 16) + fmt
    body += b"data" + struct.pack("<I", len(payload)) + payload
    blob = b"RIFF" + struct.pack("<I", len(body)) + body
    source = tmp_path / "record.wav"
    source.write_bytes(blob)
    session, written = _write_format_session(
        tmp_path, layout, source, sample_rate_hz=None, channel="1"
    )
    script = _run_exported(tmp_path, session, source, written)
    assert f"CHANNEL = {'1'!r}" in script.read_text()


def test_changed_file_stops_at_the_checksum(tmp_path, fixture_npy, layout):
    session, _written = _write_format_session(tmp_path, layout, fixture_npy)
    script = tmp_path / "replay_export.py"
    export_script(session, script)
    changed = tmp_path / "record.npy"
    values = np.load(fixture_npy).copy()
    values[0] = values[0] + 1.0
    np.save(changed, values)
    out_dir = tmp_path / "changed-out"
    out_dir.mkdir()
    result = run_export(script, changed, out_dir, Path(sys.executable))
    assert result.returncode != 0
    assert "checksum" in (result.stdout + result.stderr).lower()
    assert not (out_dir / "arrays.npz").exists()


def test_wrong_sample_count_stops_before_speckit(tmp_path, fixture_npy, layout):
    from helpers import rewrite_manifest

    session, _written = _write_format_session(tmp_path, layout, fixture_npy)

    def mutate(manifest):
        manifest["signals"][0]["n_samples"] = 8001

    rewrite_manifest(session, mutate)
    script = tmp_path / "replay_export.py"
    export_script(session, script)
    text = script.read_text()
    assert "N_SAMPLES" in text
    out_dir = tmp_path / "count-out"
    out_dir.mkdir()
    result = run_export(script, fixture_npy, out_dir, Path(sys.executable))
    assert result.returncode != 0
    message = (result.stdout + result.stderr).lower()
    assert "8000" in message and "8001" in message
    assert "sample" in message
    assert not (out_dir / "arrays.npz").exists()
