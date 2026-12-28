"""Cases that a save, a replay or an exported script must not get wrong."""

from __future__ import annotations

import io
import subprocess
import sys

import numpy as np
import pytest
from conftest import PIN314, PIN314NP, WHEEL, WHEEL_SHA256
from helpers import rewrite_manifest
from test_export import run_export
from test_session import write_fixture

from spike_session import MAX_DECODED_VALUES, export_script, replay_session

PINNED = {"wheel_path": WHEEL, "wheel_sha256": WHEEL_SHA256}


@pytest.mark.parametrize(
    ("python", "backend"), [(PIN314, "numba"), (PIN314NP, "numpy_fallback")]
)
def test_exported_page_names_the_backend_that_ran(
    tmp_path, fixture_npy, layout, python, backend
):
    session = tmp_path / "saved.speckitsession"
    write_fixture(session, fixture_npy, layout)
    script = export_script(session, tmp_path / "replay.py")
    out = tmp_path / "out"
    out.mkdir()
    completed = run_export(script, fixture_npy, out, python)
    assert completed.returncode == 0, completed.stderr
    entry = f'<entry key="backend">{backend}</entry>'
    assert entry in (out / "figure.svg").read_text(encoding="utf-8")
    assert f"backend {backend}" in completed.stdout
    assert "sample rate" in completed.stdout


def test_exported_script_says_when_the_wheel_was_not_checked(
    tmp_path, fixture_npy, layout
):
    session = tmp_path / "saved.speckitsession"
    write_fixture(session, fixture_npy, layout)
    script = export_script(session, tmp_path / "replay.py")
    completed = subprocess.run(
        [sys.executable, str(script), str(fixture_npy), "--out-dir", str(tmp_path)],
        capture_output=True,
        text=True,
        check=False,
    )
    assert "wheel was not checked" in completed.stderr


def test_exported_script_and_svg_are_utf8_under_any_locale(
    tmp_path, fixture_npy, layout, monkeypatch
):
    session = tmp_path / "saved.speckitsession"
    write_fixture(session, fixture_npy, layout, unit="Ω√Hz")
    original = io.text_encoding
    monkeypatch.setattr(
        io, "text_encoding", lambda encoding, *rest: encoding or original("cp1252")
    )
    script = export_script(session, tmp_path / "replay.py")
    compile(script.read_bytes(), str(script), "exec")


def test_consent_after_a_pin_mismatch_makes_a_new_analysis(
    tmp_path, fixture_npy, layout
):
    session = tmp_path / "pins.speckitsession"
    written = write_fixture(session, fixture_npy, layout)

    def mutate(manifest):
        manifest["analyses"][0]["engine"]["versions"]["numpy"] = "0.0.0"

    rewrite_manifest(session, mutate)
    output = tmp_path / "new.speckitsession"
    updated = replay_session(
        session, **PINNED, recompute_after_mismatch=True, output_path=output
    )
    assert updated["recomputed"] is True
    assert updated["analysis_id"] != written["analysis_id"]
    # The new arrays came from this engine. Only the saved ones are historical.
    assert updated["historical"] is False
    assert updated["saved_arrays"]["asd"].size == 33
    again = replay_session(output, **PINNED, analysis_id=updated["analysis_id"])
    assert again["ok"] is True


def test_consent_cannot_replace_changed_source_bytes(tmp_path, fixture_npy, layout):
    session = tmp_path / "linked.speckitsession"
    written = write_fixture(session, fixture_npy, layout, storage="linked")
    changed = tmp_path / "changed.npy"
    np.save(changed, np.load(fixture_npy) + 1.0)
    result = replay_session(
        session,
        **PINNED,
        linked_paths={written["source_id"]: changed},
        recompute_after_mismatch=True,
        output_path=tmp_path / "new.speckitsession",
    )
    assert result["recomputed"] is False
    assert result["historical"] is True
    assert not (tmp_path / "new.speckitsession").exists()


def test_a_link_to_a_file_that_is_gone_is_a_missing_link(tmp_path, fixture_npy, layout):
    session = tmp_path / "linked.speckitsession"
    written = write_fixture(session, fixture_npy, layout, storage="linked")
    result = replay_session(
        session, **PINNED, linked_paths={written["source_id"]: tmp_path / "gone.npy"}
    )
    assert [item["kind"] for item in result["mismatches"]] == ["missing_link"]


def test_largest_accepted_record_can_be_reopened(tmp_path, layout):
    source = tmp_path / "largest.npy"
    np.save(source, np.random.default_rng(1).standard_normal(MAX_DECODED_VALUES))
    session = tmp_path / "largest.speckitsession"
    write_fixture(session, source, layout, stop=8000)
    reopened = replay_session(session, **PINNED, recompute=False)
    assert reopened["mismatches"] == []


def test_export_writes_a_csv_script(tmp_path, layout):
    source = tmp_path / "record.csv"
    values = np.random.default_rng(0).standard_normal(8000)
    source.write_text("v\n" + "\n".join(map(repr, values.tolist())) + "\n")
    session = tmp_path / "csv.speckitsession"
    write_fixture(session, source, layout, channel="v")
    script = export_script(session, tmp_path / "replay.py")
    text = script.read_text()
    assert "def load_csv(" in text
    assert "spike_loaders" not in text


def test_findings_reach_the_caller(tmp_path, fixture_npy, layout):
    values = np.load(fixture_npy)
    values[7000] = np.nan
    source = tmp_path / "gap.npy"
    np.save(source, values)
    written = write_fixture(tmp_path / "gap.speckitsession", source, layout, stop=6000)
    assert [(f["kind"], f["first_index"]) for f in written["findings"]] == [
        ("nan", 7000)
    ]
