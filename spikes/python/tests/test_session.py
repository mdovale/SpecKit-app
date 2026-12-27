"""Write, reopen and replay a prototype session."""

from __future__ import annotations

import json
from pathlib import Path

import numpy as np
import pytest
from conftest import DIGEST, SETTINGS, WHEEL, WHEEL_SHA256
from helpers import assert_exact_arrays

from spike_session import replay_session, write_session


def write_fixture(path: Path, source: Path, layout: dict, **changes):
    request = {
        "sample_rate_hz": 20.0,
        "unit": "V",
        "channel": None,
        "gain": 1.0,
        "offset": 0.0,
        "start": 0,
        "stop": 8000,
        "settings": SETTINGS,
        "uncertainty": {"kind": "analytic", "sigma": 1},
        "layout": layout,
        "storage": "embedded",
        "wheel_path": WHEEL,
        "wheel_sha256": WHEEL_SHA256,
        "repairs": [],
    }
    request.update(changes)
    return write_session(path, source, **request)


def test_embedded_round_trip(tmp_path, fixture_npy, layout):
    session = tmp_path / "embedded.speckitsession"
    written = write_fixture(session, fixture_npy, layout, storage="embedded")
    assert written["plan_digest"] == DIGEST
    replayed = replay_session(session, wheel_path=WHEEL, wheel_sha256=WHEEL_SHA256)
    assert replayed["ok"] is True
    assert replayed["historical"] is False
    assert replayed["plan_digest"] == DIGEST
    assert replayed["arrays"]["f"].size == 33
    assert_exact_arrays(replayed["arrays"], written["arrays"])


def test_linked_round_trip(tmp_path, fixture_npy, layout):
    session = tmp_path / "linked.speckitsession"
    written = write_fixture(session, fixture_npy, layout, storage="linked")
    source_id = written["source_id"]
    replayed = replay_session(
        session,
        linked_paths={source_id: fixture_npy},
        wheel_path=WHEEL,
        wheel_sha256=WHEEL_SHA256,
    )
    assert replayed["ok"] is True
    assert_exact_arrays(replayed["arrays"], written["arrays"])


def test_fixture_digest_bins_nan_and_bits(tmp_path, fixture_npy, layout):
    session = tmp_path / "fixture.speckitsession"
    written = write_fixture(session, fixture_npy, layout)
    assert written["plan_digest"] == DIGEST
    assert written["arrays"]["f"].size == 33
    assert np.isnan(written["arrays"]["asd_emp_dev"])[0]
    assert not np.isnan(written["arrays"]["asd_emp_dev"])[1:].any()
    reopened = replay_session(
        session,
        wheel_path=WHEEL,
        wheel_sha256=WHEEL_SHA256,
        recompute=False,
    )
    for name, values in written["arrays"].items():
        assert reopened["saved_arrays"][name].tobytes() == values.tobytes()
    replayed = replay_session(session, wheel_path=WHEEL, wheel_sha256=WHEEL_SHA256)
    assert_exact_arrays(replayed["arrays"], written["arrays"])


def test_calibration_and_subrange(tmp_path, fixture_npy, layout):
    session = tmp_path / "calibrated.speckitsession"
    written = write_fixture(
        session,
        fixture_npy,
        layout,
        gain=0.5,
        offset=0.25,
        start=1000,
        stop=7000,
    )
    samples = np.load(fixture_npy)
    from speckit import SpectrumAnalyzer

    direct = SpectrumAnalyzer(
        0.5 * samples[1000:7000] + 0.25, fs=20.0, **SETTINGS
    ).compute()
    np.testing.assert_array_equal(written["arrays"]["asd"], direct.asd)
    replayed = replay_session(session, wheel_path=WHEEL, wheel_sha256=WHEEL_SHA256)
    assert replayed["ok"] is True
    assert_exact_arrays(replayed["arrays"], written["arrays"])


@pytest.mark.parametrize(
    "uncertainty",
    [
        {"kind": "empirical", "sigma": 1},
        {"kind": "analytic", "sigma": 3},
    ],
)
def test_uncertainty_kind_and_sigma(tmp_path, fixture_npy, layout, uncertainty):
    session = tmp_path / "uncertainty.speckitsession"
    written = write_fixture(session, fixture_npy, layout, uncertainty=uncertainty)
    width_name = "asd_emp_dev" if uncertainty["kind"] == "empirical" else "asd_dev"
    width = written["arrays"][width_name]
    sigma = uncertainty["sigma"]
    np.testing.assert_array_equal(
        written["arrays"]["band_lower"], written["arrays"]["asd"] - sigma * width
    )
    replayed = replay_session(session, wheel_path=WHEEL, wheel_sha256=WHEEL_SHA256)
    assert replayed["ok"] is True
    assert_exact_arrays(replayed["arrays"], written["arrays"])


def test_saved_backend_label_is_kept(tmp_path, fixture_npy, layout):
    session = tmp_path / "label.speckitsession"
    written = write_fixture(session, fixture_npy, layout)
    replayed = replay_session(session, wheel_path=WHEEL, wheel_sha256=WHEEL_SHA256)
    assert replayed["saved_backend"] == written["backend"]
    manifest = json.loads(
        __import__("spike_python").read_session(
            session.read_bytes(), 64 * 1024 * 1024, 128 * 1024 * 1024
        )[0]
    )
    assert manifest["analyses"][0]["engine"]["backend"] == written["backend"]
