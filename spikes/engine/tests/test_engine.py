"""The adapter must return SpecKit's own arrays and an honest backend label."""

import json
import struct
import subprocess
import sys
from pathlib import Path

import numpy as np
import pytest
from speckit import SpectrumAnalyzer, numba_status

ENGINE = Path(__file__).parents[1]
sys.path.insert(0, str(ENGINE))
import spike_engine

DIGEST = "8d2f75b3afe7c9f90e032e53cf8a4fa5abb659cb717def1325837126e8a93885"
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
def samples():
    return np.random.default_rng(0).standard_normal(8000)


def request_for(**changes):
    request = {
        "sample_rate_hz": 20.0,
        "start": 0,
        "stop": 8000,
        "gain": 1.0,
        "offset": 0.0,
        "repairs": [],
        "settings": SETTINGS,
        "uncertainty": {"kind": "analytic", "sigma": 1},
    }
    return request | changes


def test_arrays_equal_direct_speckit(samples):
    direct = SpectrumAnalyzer(samples, fs=20.0, **SETTINGS).compute()
    digest, arrays = spike_engine.compute(samples, request_for())
    assert digest == DIGEST
    for name in ("f", "asd", "asd_dev", "asd_emp_dev", "nu"):
        np.testing.assert_array_equal(arrays[name], getattr(direct, name))
    np.testing.assert_array_equal(arrays["band_upper"], direct.asd + direct.asd_dev)
    np.testing.assert_array_equal(arrays["one_average"], direct.K == 1)
    assert {value.dtype.str for value in arrays.values()} == {"<f8"}


def test_calibration_and_subrange(samples):
    request = request_for(gain=2.5, offset=-3.0, start=100, stop=7100)
    direct = SpectrumAnalyzer(
        2.5 * samples[100:7100] - 3.0, fs=20.0, **SETTINGS
    ).compute()
    _, arrays = spike_engine.compute(samples, request)
    np.testing.assert_array_equal(arrays["asd"], direct.asd)


def test_empirical_width_is_unavailable_for_one_segment(samples):
    request = request_for(uncertainty={"kind": "empirical", "sigma": 2})
    _, arrays = spike_engine.compute(samples, request)
    np.testing.assert_array_equal(np.isnan(arrays["band_lower"]), arrays["K"] < 2)


@pytest.mark.parametrize(
    "changes",
    [
        {"stop": 8001},
        {"start": 5, "stop": 5},
        {"repairs": [{"kind": "interpolate"}]},
        {"uncertainty": {"kind": "analytic", "sigma": 4}},
    ],
)
def test_invalid_request_is_refused(samples, changes):
    with pytest.raises((ValueError, NotImplementedError)):
        spike_engine.compute(samples, request_for(**changes))


def test_lower_precision_is_refused(samples):
    with pytest.raises(TypeError):
        spike_engine.compute(samples.astype(np.float32), request_for())


def test_backend_label_matches_speckit():
    engine = spike_engine.describe("0" * 64)
    enabled = numba_status().enabled
    assert (engine["backend"] == "numba") == enabled
    assert (engine["fallback_reason"] is None) == enabled


def exchange(process, message):
    text = json.dumps(message).encode()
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
    command = [sys.executable, str(ENGINE / "spike_engine.py"), "0" * 64]
    with subprocess.Popen(
        command, stdin=subprocess.PIPE, stdout=subprocess.PIPE
    ) as process:
        base = request_for(schema_version=0, samples_path=str(path), op="compute")
        reply, arrays = exchange(process, base | {"id": 7, "stop": 9000})
        assert (reply["id"], reply["ok"]) == (7, False)
        assert not arrays
        reply, arrays = exchange(process, base | {"id": 8})
        assert (reply["id"], reply["ok"], reply["plan_digest"]) == (8, True, DIGEST)
        _, expected = spike_engine.compute(samples, request_for())
        for name, value in expected.items():
            np.testing.assert_array_equal(arrays[name], value)
        process.stdin.close()
        assert process.wait(timeout=30) == 0


def test_unloadable_numba_gives_a_reason(tmp_path):
    (tmp_path / "numba.py").write_text("raise OSError('library not loaded')\n")
    code = (
        "import sys; sys.path[:0] = sys.argv[1:]; import json, spike_engine;"
        "print(json.dumps(spike_engine.describe('0' * 64)))"
    )
    output = subprocess.run(
        [sys.executable, "-c", code, str(tmp_path), str(ENGINE)],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    engine = json.loads(output)
    assert engine["backend"] == "numpy_fallback"
    assert engine["fallback_reason"] == "OSError: library not loaded"
