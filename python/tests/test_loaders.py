"""Loaders return float64 samples and can be copied into a script."""

from __future__ import annotations

import io
import json
import struct
import zipfile

import numpy as np
import pytest
from speckit_loaders import (
    LoadError,
    export_imports,
    exported_loader_source,
    load_csv,
    load_npy,
    load_npz,
    load_tsv,
    load_wav,
    loader_for_format,
)


def npy_bytes(array: np.ndarray) -> bytes:
    buffer = io.BytesIO()
    np.save(buffer, array, allow_pickle=False)
    return buffer.getvalue()


def wav_bytes(*, channels, sample_rate, audio_format, bits, payload) -> bytes:
    bytes_per_sample = bits // 8
    block_align = channels * bytes_per_sample
    fmt = bytearray()
    fmt.extend(audio_format.to_bytes(2, "little"))
    fmt.extend(channels.to_bytes(2, "little"))
    fmt.extend(sample_rate.to_bytes(4, "little"))
    fmt.extend((sample_rate * block_align).to_bytes(4, "little"))
    fmt.extend(block_align.to_bytes(2, "little"))
    fmt.extend(bits.to_bytes(2, "little"))
    body = bytearray(b"WAVE")
    body.extend(b"fmt ")
    body.extend(len(fmt).to_bytes(4, "little"))
    body.extend(fmt)
    body.extend(b"data")
    body.extend(len(payload).to_bytes(4, "little"))
    body.extend(payload)
    out = bytearray(b"RIFF")
    out.extend(len(body).to_bytes(4, "little"))
    out.extend(body)
    return bytes(out)


def zip_bytes(members: dict[str, bytes]) -> bytes:
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w") as archive:
        for name, data in members.items():
            archive.writestr(name, data)
    return buffer.getvalue()


def test_npy_float64_round_trip():
    values = np.array([1.0, -0.0, np.nan], dtype="<f8")
    loaded = load_npy(npy_bytes(values), None)
    assert loaded.tobytes() == values.tobytes()


def test_npz_column_and_csv_header():
    matrix = npy_bytes(np.array([[1.0, 2.0], [3.0, 4.0]], dtype="<f8"))
    packed = zip_bytes({"grid.npy": matrix})
    np.testing.assert_array_equal(load_npz(packed, "grid/1"), [2.0, 4.0])
    payload = b"t,x\n0.0,1.5\n0.05,2.5\n"
    np.testing.assert_array_equal(load_csv(payload, "x"), [1.5, 2.5])
    np.testing.assert_array_equal(load_tsv(b"1.0\t2.0\n3.0\t4.0\n", "1"), [2.0, 4.0])


def test_wav_pcm16_keeps_stored_values():
    payload = wav_bytes(
        channels=1,
        sample_rate=16_000,
        audio_format=1,
        bits=16,
        payload=struct.pack("<hhhh", 0, 32767, -32768, -32768),
    )
    np.testing.assert_array_equal(
        load_wav(payload, None), [0.0, 32767.0, -32768.0, -32768.0]
    )


def test_unknown_format_is_refused():
    with pytest.raises(LoadError, match="unsupported source format"):
        loader_for_format("hdf5")
    with pytest.raises(LoadError, match="unsupported source format"):
        exported_loader_source("hdf5")


@pytest.mark.parametrize("fmt", ["npy", "npz", "csv", "tsv", "wav"])
def test_exported_loader_source_runs(fmt):
    source = exported_loader_source(fmt)
    assert "class LoadError" in source
    namespace: dict = {}
    exec(export_imports(fmt) + "\n" + source, namespace)  # noqa: S102
    loader = namespace[f"load_{fmt}"]
    if fmt == "npy":
        values = loader(npy_bytes(np.array([1.0, 2.0])), None)
    elif fmt == "npz":
        values = loader(zip_bytes({"x.npy": npy_bytes(np.array([3.0, 4.0]))}), None)
    elif fmt in ("csv", "tsv"):
        values = loader(b"1.5\n2.5\n", None)
    else:
        blob = wav_bytes(
            channels=1,
            sample_rate=8_000,
            audio_format=1,
            bits=16,
            payload=struct.pack("<hh", 3, -4),
        )
        values = loader(blob, None)
    assert values.dtype == np.float64
    assert values.ndim == 1


def host_samples(name: str, payload: bytes, **fields) -> bytes:
    """Return the float64 bytes the host sends to the engine."""
    speckit_host = pytest.importorskip("speckit_host")
    document = speckit_host.Document()

    def call(command, data=b""):
        text, out = document.call(json.dumps(command), data)
        reply = json.loads(text)
        assert reply["ok"], reply
        return out

    call({"op": "import", "session_id": "s", "name": name, "path": None}, payload)
    call({"op": "configure_import", **fields})
    call({"op": "confirm_import"})
    return call({"op": "compute_request"})


TABLE = "a,b\n0.1,1e-3\r\n-0,2.5\n\n1e300,4.9e-324\n"
WAV_KINDS = {
    "pcm16": (1, 16, struct.pack("<4h", 1, -2, 32767, -32768)),
    "pcm24": (1, 24, bytes([1, 0, 0, 255, 255, 255, 0, 0, 128, 255, 255, 127])),
    "pcm32": (1, 32, struct.pack("<4i", 1, -2, 2**31 - 1, -(2**31))),
    "float32": (3, 32, struct.pack("<4f", 0.1, -2.0, 1e-30, 3.5)),
    "float64": (3, 64, struct.pack("<4d", 0.1, -2.0, 1e-300, 3.5)),
}


@pytest.mark.parametrize("dtype", ["<f8", ">f8", "<f4", "<i2", "<i8", "u1"])
def test_npy_matches_the_host(dtype):
    payload = npy_bytes(np.array([1, 0, 2, 100], dtype=dtype))
    expected = host_samples("x.npy", payload, sample_rate_hz=20.0)
    assert load_npy(payload, None).tobytes() == expected


def test_npz_matches_the_host():
    grid = npy_bytes(np.array([[1.0, 2.0], [3.0, 4.0]]))
    payload = zip_bytes({"dir/grid.npy": grid, "x.npy": npy_bytes(np.arange(3.0))})
    fields = {"channel": "dir/grid/1", "sample_rate_hz": 20.0}
    expected = host_samples("x.npz", payload, **fields)
    assert load_npz(payload, "dir/grid/1").tobytes() == expected


@pytest.mark.parametrize("fmt", ["csv", "tsv"])
@pytest.mark.parametrize("header", ["detect", "present"])
def test_named_table_matches_the_host(fmt, header):
    text = TABLE if fmt == "csv" else TABLE.replace(",", "\t")
    fields = {"channel": "b", "sample_rate_hz": 20.0, "csv_header": header}
    expected = host_samples(f"x.{fmt}", text.encode(), **fields)
    loader = loader_for_format(fmt)
    assert loader(text.encode(), "b", header).tobytes() == expected


@pytest.mark.parametrize(("header", "count"), [("absent", 3), ("present", 2)])
def test_numeric_first_row_follows_the_header_choice(header, count):
    payload = b"1\n2\n3\n"
    channel = "0" if header == "absent" else "1"
    fields = {"channel": channel, "sample_rate_hz": 20.0, "csv_header": header}
    expected = host_samples("x.csv", payload, **fields)
    loaded = loader_for_format("csv")(payload, channel, header)
    assert loaded.size == count
    assert loaded.tobytes() == expected


@pytest.mark.parametrize("kind", WAV_KINDS)
def test_wav_matches_the_host(kind):
    audio_format, bits, data = WAV_KINDS[kind]
    payload = wav_bytes(
        channels=2, sample_rate=8000, audio_format=audio_format, bits=bits, payload=data
    )
    expected = host_samples("x.wav", payload, channel="1")
    assert loader_for_format("wav")(payload, "1").tobytes() == expected
