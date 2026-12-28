"""The adapter must return SpecKit's own arrays and an honest backend label."""

from __future__ import annotations

import json
import os
import struct
import subprocess
import sys
from pathlib import Path

import numpy as np
import pytest
from speckit import SpectrumAnalyzer, numba_status
from speckit.dsp import resample_series

ENGINE = Path(__file__).parents[1]
sys.path.insert(0, str(ENGINE))
import speckit_engine

DIGEST = "8d2f75b3afe7c9f90e032e53cf8a4fa5abb659cb717def1325837126e8a93885"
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
SCHEMA = "speckit-request/1"


@pytest.fixture
def samples():
    return np.random.default_rng(0).standard_normal(8000)


def request_for(**changes):
    request = {
        "schema": SCHEMA,
        "id": 7,
        "op": "compute",
        "revision": 3,
        "destination": "spectrum",
        "kind": "full",
        "sample_rate_hz": 20.0,
        "start": 0,
        "stop": 8000,
        "gain": 1.0,
        "offset": 0.0,
        "repairs": [],
        "settings": SETTINGS,
        "uncertainty": {"kind": "analytic", "sigma": 1},
        "expected_plan_digest": None,
    }
    return request | changes


def handle(request, samples):
    return speckit_engine.handle(request, samples, WHEEL_SHA256)


def test_arrays_equal_direct_speckit(samples):
    analyzer = SpectrumAnalyzer(samples, fs=20.0, **SETTINGS)
    digest = analyzer.spectral_plan().digest()
    direct = analyzer.compute()
    header, arrays = handle(request_for(), samples)
    assert header["ok"] is True
    assert header["schema"] == SCHEMA
    assert header["id"] == 7
    assert header["plan_digest"] == DIGEST == digest
    assert header["arrays"][0] == ["f", 33]
    assert len(header["arrays"]) == 9
    for name in ("f", "asd", "asd_dev", "asd_emp_dev", "nu"):
        np.testing.assert_array_equal(arrays[name], getattr(direct, name))
    np.testing.assert_array_equal(arrays["K"], np.asarray(direct.K, dtype="<f8"))
    np.testing.assert_array_equal(arrays["band_upper"], direct.asd + direct.asd_dev)
    np.testing.assert_array_equal(arrays["one_average"], direct.K == 1)
    assert {value.dtype.str for value in arrays.values()} == {"<f8"}
    plan_header, plan_arrays = handle(request_for(op="plan"), samples)
    assert plan_header["plan_digest"] == DIGEST
    assert plan_arrays == {}


def test_calibration_repair_and_subrange(samples):
    dirty = samples.copy()
    dirty[0] = np.nan
    dirty[50] = np.nan
    dirty[51] = np.inf
    dirty[-1] = np.nan
    request = request_for(
        gain=2.5,
        offset=-3.0,
        start=10,
        stop=7100,
        repairs=[{"kind": "interpolate_nonfinite"}],
    )
    calibrated = 2.5 * dirty - 3.0
    finite = np.isfinite(calibrated)
    index = np.arange(calibrated.size, dtype=np.float64)
    filled = resample_series(index[finite], calibrated[finite], index)
    repaired = calibrated.copy()
    has_left = np.zeros(calibrated.size, dtype=bool)
    has_right = np.zeros(calibrated.size, dtype=bool)
    has_left[1:] = np.logical_or.accumulate(finite[:-1])
    has_right[:-1] = np.logical_or.accumulate(finite[::-1])[:-1][::-1]
    interior = (~finite) & has_left & has_right
    repaired[interior] = filled[interior]
    direct = SpectrumAnalyzer(repaired[10:7100], fs=20.0, **SETTINGS).compute()
    header, arrays = handle(request, dirty)
    assert header["ok"] is True
    np.testing.assert_array_equal(arrays["asd"], direct.asd)
    np.testing.assert_array_equal(arrays["f"], direct.f)


def test_edge_nonfinite_surfaces_speckit_error(samples):
    dirty = samples.copy()
    dirty[0] = np.nan
    header, arrays = handle(
        request_for(repairs=[{"kind": "interpolate_nonfinite"}]), dirty
    )
    assert header["ok"] is False
    assert header["error"].startswith("ValueError: ")
    assert "non-finite" in header["error"]
    assert arrays == {}
    with pytest.raises(ValueError, match="non-finite"):
        SpectrumAnalyzer(dirty, fs=20.0, **SETTINGS)


def test_digest_mismatch_computes_nothing(samples, monkeypatch):
    called = {"compute": False}
    original = SpectrumAnalyzer.compute

    def wrapped(self):
        called["compute"] = True
        return original(self)

    monkeypatch.setattr(SpectrumAnalyzer, "compute", wrapped)
    header, arrays = handle(request_for(expected_plan_digest="0" * 64), samples)
    assert header["ok"] is True
    assert header["digest_mismatch"] is True
    assert header["plan_digest"] == DIGEST
    assert header["arrays"] == []
    assert arrays == {}
    assert called["compute"] is False


def test_errors_propagate(samples):
    header, arrays = handle(request_for(stop=8001), samples)
    assert header["ok"] is False
    assert header["error"].startswith("ValueError: ")
    assert arrays == {}
    header, _ = handle(request_for(schema="other"), samples)
    assert header["ok"] is False


def test_backend_label_matches_speckit():
    header, arrays = handle({"schema": SCHEMA, "id": 0, "op": "describe"}, None)
    engine = header["engine"]
    enabled = numba_status().enabled
    if enabled:
        assert engine["backend"] == "numba"
        assert engine["fallback_reason"] is None
    else:
        assert engine["backend"] == "numpy_fallback"
        assert engine["fallback_reason"] == numba_status().reason
    assert engine["speckit_wheel_sha256"] == WHEEL_SHA256
    assert arrays == {}
    steps_header, _ = handle({"schema": SCHEMA, "id": 0, "op": "warm_up_steps"}, None)
    if enabled:
        ids = [step["id"] for step in steps_header["steps"]]
        assert ids == [
            "kaiser_plan",
            "per_bin_order_m1",
            "per_bin_order_0",
            "per_bin_poly",
        ]
    else:
        assert steps_header["steps"] == []


def test_use_numpy_switches_only_this_process():
    code = """
import json, sys
import speckit_engine
ask = lambda op: speckit_engine.handle(
    {"schema": "speckit-request/1", "id": 0, "op": op}, None, "0" * 64
)[0]
print(json.dumps([ask("use_numpy"), ask("describe"), ask("warm_up_steps")]))
"""
    ran = subprocess.run(
        [sys.executable, "-c", code],
        cwd=Path(speckit_engine.__file__).parent,
        capture_output=True,
        text=True,
        check=True,
    )
    switched, described, steps = json.loads(ran.stdout)
    assert switched["ok"] is True
    assert switched["engine"] == described["engine"]
    assert described["engine"]["backend"] == "numpy_fallback"
    assert described["engine"]["fallback_reason"]
    assert steps["steps"] == []


def test_warm_up_leaves_later_calculation_fast(tmp_path):
    env = os.environ.copy()
    env["NUMBA_CACHE_DIR"] = str(tmp_path / "cache")
    env["PYTHONPATH"] = str(ENGINE)
    code = r"""
import json, sys, time
import numpy as np
import speckit_engine
from speckit import SpectrumAnalyzer, numba_status

sha = "0" * 64
steps_header, _ = speckit_engine.handle(
    {"schema": "speckit-request/1", "id": 0, "op": "warm_up_steps"}, None, sha
)
times = []
if numba_status().enabled:
    for step in steps_header["steps"]:
        t0 = time.perf_counter()
        header, _ = speckit_engine.handle(
            {"schema": "speckit-request/1", "id": 0, "op": "warm_up", "step": step["id"]},
            None,
            sha,
        )
        if not header["ok"]:
            raise SystemExit(header)
        times.append((step["id"], time.perf_counter() - t0))
x = np.random.default_rng(0).standard_normal(8000)
settings = dict(Jdes=40, Kdes=10, win="kaiser", psll=200, order=0, olap=0.5,
                scheduler="vectorized_ltf")
t0 = time.perf_counter()
SpectrumAnalyzer(x, fs=20.0, **settings).compute()
elapsed = time.perf_counter() - t0
print(json.dumps({"enabled": numba_status().enabled, "steps": times, "compute_s": elapsed}))
"""
    result = subprocess.run(
        [sys.executable, "-c", code],
        check=True,
        capture_output=True,
        text=True,
        env=env,
    )
    report = json.loads(result.stdout.strip().splitlines()[-1])
    if report["enabled"]:
        assert report["compute_s"] < 1.0
        assert report["steps"]
    else:
        assert report["steps"] == []


def exchange(process, message):
    text = json.dumps(message, allow_nan=False).encode()
    process.stdin.write(struct.pack("<I", len(text)) + text)
    process.stdin.flush()
    size = struct.unpack("<I", process.stdout.read(4))[0]
    reply = json.loads(process.stdout.read(size))
    arrays = {
        name: np.frombuffer(process.stdout.read(8 * count), "<f8")
        for name, count in reply["arrays"]
    }
    return reply, arrays


def test_service_reports_errors_and_continues(samples, tmp_path):
    path = tmp_path / "samples.f64"
    path.write_bytes(samples.astype("<f8").tobytes())
    command = [sys.executable, str(ENGINE / "speckit_engine.py"), WHEEL_SHA256]
    with subprocess.Popen(
        command, stdin=subprocess.PIPE, stdout=subprocess.PIPE
    ) as process:
        base = request_for(
            samples_path=str(path),
            samples_offset=0,
            samples_count=8000,
        )
        reply, arrays = exchange(process, base | {"id": 7, "stop": 9000})
        assert (reply["id"], reply["ok"]) == (7, False)
        assert reply["error"].startswith("ValueError: ")
        assert not arrays
        missing = {"samples_path": str(tmp_path / "missing.f64")}
        reply, arrays = exchange(process, base | {"id": 9} | missing)
        assert (reply["id"], reply["ok"], arrays) == (9, False, {})
        assert reply["error"].startswith("FileNotFoundError: ")
        reply, arrays = exchange(process, base | {"id": 8})
        assert (reply["id"], reply["ok"], reply["plan_digest"]) == (8, True, DIGEST)
        _, expected = handle(request_for(), samples)
        for name, value in expected.items():
            np.testing.assert_array_equal(arrays[name], value)
        # Windows refuses this while the engine still maps the file.
        path.unlink()
        process.stdin.close()
        assert process.wait(timeout=30) == 0
