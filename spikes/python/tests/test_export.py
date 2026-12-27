"""The exported script rebuilds the arrays and the default figure."""

from __future__ import annotations

import os
import subprocess
import sys
from pathlib import Path

import numpy as np
from conftest import LIB, PIN314, PIN314NP, WHEEL
from helpers import assert_exact_arrays
from test_session import write_fixture

from spike_session import export_script, render_arrays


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
