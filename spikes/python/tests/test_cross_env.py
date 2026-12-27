"""Replay a session written in the other pinned environment."""

from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path

import numpy as np
from conftest import LIB, PIN314, PIN314NP, ROOT, WHEEL, WHEEL_SHA256
from helpers import assert_parity_arrays
from test_session import write_fixture

from spike_session import replay_session


def other_python() -> Path:
    current = Path(sys.prefix).resolve()
    if current == PIN314.parent.parent.resolve():
        return PIN314NP
    return PIN314


def test_cross_environment_replay(tmp_path, fixture_npy, layout):
    session = tmp_path / "cross.speckitsession"
    written = write_fixture(session, fixture_npy, layout)
    worker = Path(__file__).resolve().parent / "replay_worker.py"
    report = tmp_path / "report.json"
    env = os.environ.copy()
    env["PYTHONPATH"] = os.pathsep.join(
        [str(LIB), str(ROOT), str(ROOT.parent / "engine")]
    )
    other = other_python()
    completed = subprocess.run(
        [
            str(other),
            str(worker),
            str(session),
            str(WHEEL),
            WHEEL_SHA256,
            str(report),
        ],
        env=env,
        capture_output=True,
        text=True,
        check=False,
    )
    assert completed.returncode == 0, completed.stderr
    payload = json.loads(report.read_text())
    assert payload["ok"] is True
    assert payload["historical"] is False
    assert payload["backend_change"] is not None
    assert payload["saved_backend"] == written["backend"]
    loaded = dict(np.load(str(report) + ".npz"))
    worst = assert_parity_arrays(loaded, written["arrays"])
    print("cross-environment worst bin", worst)
    local = replay_session(session, wheel_path=WHEEL, wheel_sha256=WHEEL_SHA256)
    assert local["saved_backend"] == written["backend"]
