"""Replay stops on a mismatch and keeps the saved arrays historical."""

from __future__ import annotations

import json

import numpy as np
import pytest
from conftest import SETTINGS, WHEEL, WHEEL_SHA256
from helpers import rewrite_manifest
from test_session import write_fixture

from spike_session import replay_session, write_session


def test_missing_link(tmp_path, fixture_npy, layout):
    session = tmp_path / "linked.speckitsession"
    write_fixture(session, fixture_npy, layout, storage="linked")
    result = replay_session(session, wheel_path=WHEEL, wheel_sha256=WHEEL_SHA256)
    assert result["ok"] is False
    assert result["historical"] is True
    assert result["recomputed"] is False
    assert any(item["kind"] == "missing_link" for item in result["mismatches"])


def test_changed_sample_same_length(tmp_path, fixture_npy, layout):
    session = tmp_path / "linked.speckitsession"
    written = write_fixture(session, fixture_npy, layout, storage="linked")
    changed = tmp_path / "changed.npy"
    values = np.load(fixture_npy).copy()
    values[0] = values[0] + 1.0
    np.save(changed, values)
    assert changed.stat().st_size == fixture_npy.stat().st_size
    result = replay_session(
        session,
        linked_paths={written["source_id"]: changed},
        wheel_path=WHEEL,
        wheel_sha256=WHEEL_SHA256,
    )
    assert result["ok"] is False
    assert result["historical"] is True
    assert result["recomputed"] is False
    assert any(item["kind"] == "checksum" for item in result["mismatches"])


def test_changed_settings(tmp_path, fixture_npy, layout):
    session = tmp_path / "settings.speckitsession"
    write_fixture(session, fixture_npy, layout)

    def mutate(manifest):
        manifest["analyses"][0]["settings"]["Jdes"] = 41

    rewrite_manifest(session, mutate)
    result = replay_session(session, wheel_path=WHEEL, wheel_sha256=WHEEL_SHA256)
    assert result["ok"] is False
    assert result["historical"] is True
    assert result["recomputed"] is False
    assert any(item["kind"] == "plan_digest" for item in result["mismatches"])


def test_wrong_saved_digest(tmp_path, fixture_npy, layout):
    session = tmp_path / "digest.speckitsession"
    write_fixture(session, fixture_npy, layout)

    def mutate(manifest):
        manifest["analyses"][0]["plan_digest"] = "0" * 64

    rewrite_manifest(session, mutate)
    result = replay_session(session, wheel_path=WHEEL, wheel_sha256=WHEEL_SHA256)
    assert result["ok"] is False
    assert result["historical"] is True
    assert any(item["kind"] == "plan_digest" for item in result["mismatches"])


def test_changed_numpy_pin(tmp_path, fixture_npy, layout):
    session = tmp_path / "pins.speckitsession"
    write_fixture(session, fixture_npy, layout)

    def mutate(manifest):
        manifest["analyses"][0]["engine"]["versions"]["numpy"] = "0.0.0"

    rewrite_manifest(session, mutate)
    result = replay_session(session, wheel_path=WHEEL, wheel_sha256=WHEEL_SHA256)
    assert result["ok"] is False
    assert result["historical"] is True
    assert result["recomputed"] is False
    assert any(item["field"] == "versions.numpy" for item in result["mismatches"])


def test_unsupported_schema(tmp_path, fixture_npy, layout):
    session = tmp_path / "schema.speckitsession"
    write_fixture(session, fixture_npy, layout)

    def mutate(manifest):
        manifest["schema"] = "speckit-session-spike/9"

    rewrite_manifest(session, mutate)
    result = replay_session(session, wheel_path=WHEEL, wheel_sha256=WHEEL_SHA256)
    assert result["ok"] is False
    assert result["historical"] is True
    assert any(item["kind"] == "schema" for item in result["mismatches"])


def test_nonempty_repairs_are_refused(tmp_path, fixture_npy, layout):
    session = tmp_path / "repairs.speckitsession"
    with pytest.raises(NotImplementedError, match="repair"):
        write_session(
            session,
            fixture_npy,
            sample_rate_hz=20.0,
            unit="V",
            settings=SETTINGS,
            uncertainty={"kind": "analytic", "sigma": 1},
            layout=layout,
            wheel_path=WHEEL,
            wheel_sha256=WHEEL_SHA256,
            repairs=[{"kind": "interpolate"}],
        )


def test_recompute_after_mismatch_makes_a_new_analysis(tmp_path, fixture_npy, layout):
    session = tmp_path / "digest.speckitsession"
    written = write_fixture(session, fixture_npy, layout)

    def mutate(manifest):
        manifest["analyses"][0]["plan_digest"] = "0" * 64

    rewrite_manifest(session, mutate)
    refused = replay_session(session, wheel_path=WHEEL, wheel_sha256=WHEEL_SHA256)
    assert refused["recomputed"] is False
    updated = replay_session(
        session,
        wheel_path=WHEEL,
        wheel_sha256=WHEEL_SHA256,
        recompute_after_mismatch=True,
        output_path=tmp_path / "recomputed.speckitsession",
    )
    assert updated["recomputed"] is True
    assert updated["analysis_id"] != written["analysis_id"]
    saved = json.loads(
        __import__("spike_python").read_session(
            (tmp_path / "recomputed.speckitsession").read_bytes(),
            64 * 1024 * 1024,
            128 * 1024 * 1024,
        )[0]
    )
    ids = [item["id"] for item in saved["analyses"]]
    assert written["analysis_id"] in ids
    assert updated["analysis_id"] in ids
    old = next(
        item for item in saved["analyses"] if item["id"] == written["analysis_id"]
    )
    assert old["plan_digest"] == "0" * 64
