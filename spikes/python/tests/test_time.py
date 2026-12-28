"""Time fields stored by a session match the host inspection."""

from __future__ import annotations

import json
import struct

import numpy as np
import pytest
import spike_python
from conftest import SETTINGS, WHEEL, WHEEL_SHA256
from helpers import rewrite_manifest

from spike_session import replay_session, write_session

PINNED = {"wheel_path": WHEEL, "wheel_sha256": WHEEL_SHA256}


def _read(path):
    text, _, _ = spike_python.read_session(
        path.read_bytes(), 64 * 1024 * 1024, 128 * 1024 * 1024
    )
    return json.loads(text)


def _write(path, source, layout, **changes):
    request = {
        "unit": "V",
        "settings": SETTINGS,
        "uncertainty": {"kind": "analytic", "sigma": 1},
        "layout": layout,
        "wheel_path": WHEEL,
        "wheel_sha256": WHEEL_SHA256,
        "stop": 8000,
    }
    request.update(changes)
    return write_session(path, source, **request)


def _timestamped_csv(path, n=8000):
    times = np.arange(n, dtype=np.float64) * 0.05
    values = np.arange(n, dtype=np.float64)
    lines = ["t,x"] + [f"{t},{v}" for t, v in zip(times, values)]
    path.write_text("\n".join(lines) + "\n")
    return path


def test_timestamped_csv_round_trip_keeps_the_column_name(tmp_path, layout):
    source = _timestamped_csv(tmp_path / "record.csv")
    session = tmp_path / "csv.speckitsession"
    written = _write(session, source, layout, channel="x", time_column="t")
    signal = _read(session)["signals"][0]
    assert signal["time_column"] == "t"
    assert signal["channel"] == "x"
    assert signal["rate_origin"] == "timestamps"
    assert signal["sample_rate_hz"] == 19.999999999999996
    assert signal["sample_rate_hz"] != 20.0
    assert signal["sample_interval_s"] is None
    assert signal["start_time"] is None
    replayed = replay_session(session, **PINNED)
    assert replayed["ok"] is True
    assert replayed["arrays"]["f"].size == written["arrays"]["f"].size

    def mutate(body):
        body["analyses"][0]["plan_digest"] = "0" * 64

    rewrite_manifest(session, mutate)
    replay_session(
        session,
        **PINNED,
        recompute_after_mismatch=True,
        output_path=tmp_path / "again.speckitsession",
    )
    kept = _read(tmp_path / "again.speckitsession")["signals"][0]
    assert kept["time_column"] == "t"
    assert kept["sample_interval_s"] is None
    assert kept["start_time"] is None


@pytest.mark.parametrize(
    "start_time",
    [
        {"kind": "seconds", "value": 12.5},
        {"kind": "timestamp", "value": "2020-01-02T03:04:05.123456Z"},
    ],
)
def test_npy_interval_and_start_time(tmp_path, fixture_npy, layout, start_time):
    session = tmp_path / "interval.speckitsession"
    _write(
        session,
        fixture_npy,
        layout,
        sample_interval_s=0.05,
        start_time=start_time,
    )
    signal = _read(session)["signals"][0]
    assert signal["time_column"] is None
    assert signal["sample_interval_s"] == 0.05
    assert signal["rate_origin"] == "interval"
    assert signal["sample_rate_hz"] == 20.0
    assert signal["start_time"] == start_time
    if start_time["kind"] == "timestamp":
        assert signal["start_time"]["value"] == "2020-01-02T03:04:05.123456Z"
    replayed = replay_session(session, **PINNED)
    assert replayed["ok"] is True


def test_wav_two_data_chunks_keep_the_host_samples(tmp_path, layout):
    first = (np.arange(8000, dtype=np.int16) - 4000).tobytes()
    second = (np.arange(8000, dtype=np.int16) + 1000).tobytes()
    fmt = struct.pack("<HHIIHH", 1, 1, 20, 40, 2, 16)
    body = b"WAVE" + b"fmt " + struct.pack("<I", 16) + fmt
    body += b"data" + struct.pack("<I", len(first)) + first
    body += b"data" + struct.pack("<I", len(second)) + second
    source = tmp_path / "two-data.wav"
    source.write_bytes(b"RIFF" + struct.pack("<I", len(body)) + body)
    session = tmp_path / "two-data.speckitsession"
    written = _write(session, source, layout)
    host = np.frombuffer(
        spike_python.decode_channel(source.read_bytes(), "wav", 8000, None),
        dtype="<f8",
    )
    assert (
        host.tolist()
        == (np.arange(8000, dtype=np.int16) + 1000).astype(np.float64).tolist()
    )
    replayed = replay_session(session, **PINNED)
    assert replayed["ok"] is True
    assert written["plan_digest"] == replayed["plan_digest"]


def test_wav_uses_the_file_rate(tmp_path, layout):
    samples = np.arange(8000, dtype=np.int16)
    payload = samples.tobytes()
    fmt = struct.pack("<HHIIHH", 1, 1, 16_000, 32_000, 2, 16)
    body = b"WAVE" + b"fmt " + struct.pack("<I", 16) + fmt
    body += b"data" + struct.pack("<I", len(payload)) + payload
    source = tmp_path / "record.wav"
    source.write_bytes(b"RIFF" + struct.pack("<I", len(body)) + body)
    session = tmp_path / "wav.speckitsession"
    _write(session, source, layout)
    signal = _read(session)["signals"][0]
    assert signal["sample_rate_hz"] == 16_000.0
    assert signal["rate_origin"] == "file"
    assert signal["time_column"] is None
    assert signal["sample_interval_s"] is None
    assert signal["start_time"] is None
    replayed = replay_session(session, **PINNED)
    assert replayed["ok"] is True


@pytest.mark.parametrize(
    "changes",
    [
        {"sample_rate_hz": 20.0, "sample_interval_s": 0.05},
        {"time_column": "t"},
        {"channel": "x", "time_column": "x", "sample_rate_hz": 20.0},
        {
            "channel": "x",
            "time_column": "t",
            "start_time": {"kind": "seconds", "value": 0.0},
            "sample_rate_hz": 20.0,
        },
        {
            "sample_interval_s": 0.05,
            "start_time": {"kind": "timestamp", "value": "not-a-time"},
        },
    ],
)
def test_illegal_time_combinations_are_refused(tmp_path, fixture_npy, layout, changes):
    source = fixture_npy
    if changes.get("channel") == "x":
        source = _timestamped_csv(tmp_path / "record.csv")
    with pytest.raises(spike_python.SpikeError):
        _write(tmp_path / "bad.speckitsession", source, layout, **changes)


def test_replay_refuses_when_the_inspected_rate_differs(tmp_path, layout):
    samples = np.arange(8000, dtype=np.int16)
    payload = samples.tobytes()
    fmt = struct.pack("<HHIIHH", 1, 1, 16_000, 32_000, 2, 16)
    body = b"WAVE" + b"fmt " + struct.pack("<I", 16) + fmt
    body += b"data" + struct.pack("<I", len(payload)) + payload
    source = tmp_path / "record.wav"
    source.write_bytes(b"RIFF" + struct.pack("<I", len(body)) + body)
    session = tmp_path / "rate.speckitsession"
    _write(session, source, layout)

    def mutate(manifest):
        manifest["signals"][0]["sample_rate_hz"] = 8_000.0

    rewrite_manifest(session, mutate)
    result = replay_session(session, **PINNED)
    assert result["ok"] is False
    assert any(item["kind"] == "sample_rate" for item in result["mismatches"])


def test_old_schema_is_refused(tmp_path, fixture_npy, layout):
    session = tmp_path / "old.speckitsession"
    _write(session, fixture_npy, layout, sample_rate_hz=20.0)

    def mutate(manifest):
        manifest["schema"] = "speckit-session-spike/0"

    rewrite_manifest(session, mutate)
    result = replay_session(session, **PINNED)
    assert result["ok"] is False
    assert any(item["kind"] == "schema" for item in result["mismatches"])
