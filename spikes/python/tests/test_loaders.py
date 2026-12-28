"""Loaders return the same float64 bytes as the host decoder."""

from __future__ import annotations

import io
import struct
import zipfile

import numpy as np
import pytest
import spike_python

from spike_loaders import LoadError, load_csv, load_npy, load_npz, load_tsv, load_wav
from spike_session import MAX_DECODED_VALUES

MAX = MAX_DECODED_VALUES


def host_values(payload: bytes, fmt: str, channel=None, sample_rate_hz=20.0):
    raw = spike_python.decode_channel(payload, fmt, MAX, channel, sample_rate_hz)
    return np.frombuffer(raw, dtype="<f8").copy()


def assert_same_bytes(actual: np.ndarray, expected: np.ndarray) -> None:
    left = np.asarray(actual, dtype="<f8")
    right = np.asarray(expected, dtype="<f8")
    assert left.shape == right.shape
    assert left.tobytes() == right.tobytes()


def npy_bytes(array: np.ndarray) -> bytes:
    buffer = io.BytesIO()
    np.save(buffer, array, allow_pickle=False)
    return buffer.getvalue()


def npy_v1(descr: str, fortran: bool, shape: str, payload: bytes) -> bytes:
    dict_text = (
        f"{{'descr': '{descr}', 'fortran_order': "
        f"{'True' if fortran else 'False'}, 'shape': {shape}, }}"
    )
    header = dict_text.encode("ascii")
    prefix = 10
    unpadded = len(header) + 1
    pad = (64 - ((prefix + unpadded) % 64)) % 64
    header = header + b" " * pad + b"\n"
    out = bytearray(b"\x93NUMPY")
    out.append(1)
    out.append(0)
    out.extend(len(header).to_bytes(2, "little"))
    out.extend(header)
    out.extend(payload)
    return bytes(out)


def wav_bytes(
    *,
    channels: int,
    sample_rate: int,
    audio_format: int,
    bits: int,
    payload: bytes,
    extra_chunks: list[tuple[bytes, bytes]] | None = None,
    extensible: bool = False,
) -> bytes:
    bytes_per_sample = bits // 8
    block_align = channels * bytes_per_sample
    fmt = bytearray()
    if extensible:
        fmt.extend((0xFFFE).to_bytes(2, "little"))
    else:
        fmt.extend(audio_format.to_bytes(2, "little"))
    fmt.extend(channels.to_bytes(2, "little"))
    fmt.extend(sample_rate.to_bytes(4, "little"))
    fmt.extend((sample_rate * block_align).to_bytes(4, "little"))
    fmt.extend(block_align.to_bytes(2, "little"))
    fmt.extend(bits.to_bytes(2, "little"))
    if extensible:
        fmt.extend((22).to_bytes(2, "little"))
        fmt.extend(bits.to_bytes(2, "little"))
        fmt.extend((0).to_bytes(4, "little"))
        fmt.extend(audio_format.to_bytes(2, "little"))
        fmt.extend(b"\x00" * 14)
    chunks = [(b"fmt ", bytes(fmt))]
    if extra_chunks:
        chunks.extend(extra_chunks)
    chunks.append((b"data", payload))
    body = bytearray(b"WAVE")
    for ident, data in chunks:
        body.extend(ident)
        body.extend(len(data).to_bytes(4, "little"))
        body.extend(data)
        if len(data) % 2:
            body.append(0)
    out = bytearray(b"RIFF")
    out.extend(len(body).to_bytes(4, "little"))
    out.extend(body)
    return bytes(out)


def zip_bytes(members: dict[str, bytes], compression=zipfile.ZIP_STORED) -> bytes:
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w", compression=compression) as archive:
        for name, data in members.items():
            archive.writestr(name, data)
    return buffer.getvalue()


@pytest.mark.parametrize(
    "dtype",
    [
        "<f8",
        ">f8",
        "<f4",
        ">f4",
        "<i2",
        ">i2",
        "<i4",
        ">i4",
        "<i8",
        ">i8",
        "|i1",
        "|u1",
        "<u2",
        ">u2",
        "<u4",
        ">u4",
        "<u8",
        ">u8",
    ],
)
def test_npy_1d_dtypes_and_byte_orders_match_host(dtype):
    sample = [0, 1, 2, 7, 127] if dtype.lstrip("<>|=")[0] == "u" else [0, 1, -2, 7, 127]
    values = np.array(sample, dtype=dtype)
    payload = npy_bytes(values)
    assert_same_bytes(load_npy(payload, None), host_values(payload, "npy"))


def test_npy_fortran_2d_matches_host():
    values = np.asfortranarray(np.array([[1.0, 2.0], [3.0, 4.0]], dtype=">f4"))
    payload = npy_bytes(values)
    for channel in ("0", "1"):
        assert_same_bytes(
            load_npy(payload, channel), host_values(payload, "npy", channel)
        )


def test_npy_c_order_2d_integer_column_matches_host():
    payload = npy_v1(
        "<i2",
        False,
        "(2, 2)",
        struct.pack("<hhhh", 1, 2, 3, 4),
    )
    assert_same_bytes(load_npy(payload, "1"), host_values(payload, "npy", "1"))


def test_npy_v2_and_v3_headers_match_host():
    payload_f8 = struct.pack("<d", 9.0)
    dict_text = "{'descr': '<f8', 'fortran_order': False, 'shape': (1,), }"
    header = dict_text.encode("ascii") + b"\n"
    for major in (2, 3):
        blob = bytearray(b"\x93NUMPY")
        blob.append(major)
        blob.append(0)
        blob.extend(len(header).to_bytes(4, "little"))
        blob.extend(header)
        blob.extend(payload_f8)
        payload = bytes(blob)
        assert_same_bytes(load_npy(payload, None), host_values(payload, "npy"))


def test_npy_signed_zero_and_nan_bits_match_host():
    values = np.array(
        [1.0, -0.0, np.nan, np.float64(np.copysign(np.nan, -1.0))], dtype="<f8"
    )
    payload = npy_bytes(values)
    loaded = load_npy(payload, None)
    host = host_values(payload, "npy")
    assert loaded.tobytes() == host.tobytes()
    assert loaded.tobytes() == values.astype("<f8").tobytes()


def test_npz_stored_and_deflated_match_host():
    x = npy_bytes(np.array([1.0, 2.0], dtype="<f8"))
    y = npy_bytes(np.array([3.0, 4.0], dtype="<f8"))
    stored = zip_bytes({"x.npy": x, "y.npy": y}, zipfile.ZIP_STORED)
    deflated = zip_bytes({"x.npy": x}, zipfile.ZIP_DEFLATED)
    assert_same_bytes(load_npz(stored, "y"), host_values(stored, "npz", "y"))
    assert_same_bytes(load_npz(deflated, None), host_values(deflated, "npz"))
    matrix = npy_bytes(np.array([[1.0, 2.0], [3.0, 4.0]], dtype="<f8"))
    packed = zip_bytes({"grid.npy": matrix})
    assert_same_bytes(load_npz(packed, "grid/1"), host_values(packed, "npz", "grid/1"))
    nested_x = zip_bytes({"dir/x.npy": x})
    nested_grid = zip_bytes({"dir/grid.npy": matrix})
    assert load_npz(nested_x, "dir/x").tolist() == [1.0, 2.0]
    assert load_npz(nested_grid, "dir/grid/0").tolist() == [1.0, 3.0]
    assert load_npz(nested_grid, "dir/grid/1").tolist() == [2.0, 4.0]


def test_npz_slash_names_match_host():
    x = npy_bytes(np.array([1.0, 2.0], dtype="<f8"))
    matrix = npy_bytes(np.array([[1.0, 2.0], [3.0, 4.0]], dtype="<f8"))
    nested_x = zip_bytes({"dir/x.npy": x})
    nested_grid = zip_bytes({"dir/grid.npy": matrix})
    assert_same_bytes(
        load_npz(nested_x, "dir/x"), host_values(nested_x, "npz", "dir/x")
    )
    assert_same_bytes(
        load_npz(nested_grid, "dir/grid/1"),
        host_values(nested_grid, "npz", "dir/grid/1"),
    )


@pytest.mark.parametrize(
    ("text", "channel", "loader", "fmt"),
    [
        ("1.0\n2.0\n", None, load_csv, "csv"),
        ("v\n1.5\n2.5\n", "v", load_csv, "csv"),
        ("t,x\n0.0,1.5\n0.05,2.5\n", "x", load_csv, "csv"),
        ("t,x\n0.0,1.5\n0.05,2.5\n", "1", load_csv, "csv"),
        ("1.0\t2.0\n3.0\t4.0\n", "1", load_tsv, "tsv"),
        ('"a,b",c\n1.0,2.0\n', "c", load_csv, "csv"),
        ("  1.0  ,  2.0\n  3.0 , 4.0\n", "0", load_csv, "csv"),
        ("1.0\n\n2.0\n", None, load_csv, "csv"),
        ("1.0\r\n2.0\r\n", None, load_csv, "csv"),
        ("1_0\n2.0\n", "1_0", load_csv, "csv"),
        ("1_000.0\n2.0\n", "1_000.0", load_csv, "csv"),
        ("١٢\n2.0\n", "١٢", load_csv, "csv"),
        ("2024_01\n1.5\n2.5\n", "2024_01", load_csv, "csv"),
        ("1\r2\r3\n4\n", None, load_csv, "csv"),
        ("t,x\r0.0,1.5\r0.05,2.5\r", "x", load_csv, "csv"),
        ('"a\rb",x\n1.0,2.0\n3.0,4.0\n', "a\rb", load_csv, "csv"),
        ('"a\rb",x\n1.0,2.0\n3.0,4.0\n', "x", load_csv, "csv"),
        ('"a\r\nb",x\n1.0,2.0\n', "a\r\nb", load_csv, "csv"),
        ('"a\nb",x\n1.0,2.0\n', "a\nb", load_csv, "csv"),
    ],
)
def test_csv_and_tsv_tables_match_host(text, channel, loader, fmt):
    payload = text.encode("utf-8")
    assert_same_bytes(loader(payload, channel), host_values(payload, fmt, channel))


def test_csv_bom_quoted_escape_and_header_detect_match_host():
    payload = b"\xef\xbb\xbf" + b'name\n"1.5"\n"2.5"\n'
    assert_same_bytes(load_csv(payload, "name"), host_values(payload, "csv", "name"))
    quoted = b'"say ""hi""",x\n1.0,2.0\n'
    assert_same_bytes(load_csv(quoted, "x"), host_values(quoted, "csv", "x"))


def test_csv_name_wins_over_index():
    payload = b"1,n\n3.0,4.0\n5.0,6.0\n"
    # Header names are "1" and "n". Channel "1" is the name, not index 1.
    assert_same_bytes(load_csv(payload, "1"), host_values(payload, "csv", "1"))
    loaded = load_csv(payload, "1")
    assert loaded.tolist() == [3.0, 5.0]


def test_wav_pcm_and_float_keep_stored_values():
    pcm16 = wav_bytes(
        channels=1,
        sample_rate=16_000,
        audio_format=1,
        bits=16,
        payload=struct.pack("<hhhh", 0, 32767, -32768, -32768),
    )
    assert_same_bytes(load_wav(pcm16, None), host_values(pcm16, "wav"))
    pcm24 = wav_bytes(
        channels=1,
        sample_rate=8_000,
        audio_format=1,
        bits=24,
        payload=bytes([0x00, 0x00, 0x80, 0xFF, 0xFF, 0x7F]),
    )
    loaded = load_wav(pcm24, None)
    assert loaded.tolist() == [-8_388_608.0, 8_388_607.0]
    assert_same_bytes(loaded, host_values(pcm24, "wav"))
    pcm32 = wav_bytes(
        channels=1,
        sample_rate=8_000,
        audio_format=1,
        bits=32,
        payload=struct.pack("<ii", -2_147_483_648, 2_147_483_647),
    )
    assert_same_bytes(load_wav(pcm32, None), host_values(pcm32, "wav"))
    f32 = wav_bytes(
        channels=1,
        sample_rate=8_000,
        audio_format=3,
        bits=32,
        payload=struct.pack("<ff", 0.5, -1.25),
    )
    assert_same_bytes(load_wav(f32, None), host_values(f32, "wav"))
    f64 = wav_bytes(
        channels=1,
        sample_rate=8_000,
        audio_format=3,
        bits=64,
        payload=struct.pack("<dd", 1.0, -0.0),
    )
    loaded = load_wav(f64, None)
    host = host_values(f64, "wav")
    assert loaded.tobytes() == host.tobytes()
    assert loaded.tobytes() == struct.pack("<dd", 1.0, -0.0)


def test_wav_multichannel_and_odd_chunk_match_host():
    payload = struct.pack("<hhhh", 1, 10, 2, 20)
    stereo = wav_bytes(
        channels=2,
        sample_rate=8_000,
        audio_format=1,
        bits=16,
        payload=payload,
        extra_chunks=[(b"LIST", b"odd")],
    )
    assert_same_bytes(load_wav(stereo, "0"), host_values(stereo, "wav", "0"))
    assert_same_bytes(load_wav(stereo, "1"), host_values(stereo, "wav", "1"))
    extensible = wav_bytes(
        channels=1,
        sample_rate=8_000,
        audio_format=1,
        bits=16,
        payload=struct.pack("<hh", 3, -4),
        extensible=True,
    )
    assert_same_bytes(load_wav(extensible, None), host_values(extensible, "wav"))


def test_wav_two_data_chunks_match_host():
    first = struct.pack("<hh", 1, 2)
    second = struct.pack("<hh", 3, 4)
    fmt = struct.pack("<HHIIHH", 1, 1, 8_000, 16_000, 2, 16)
    body = b"WAVE" + b"fmt " + struct.pack("<I", 16) + fmt
    body += b"data" + struct.pack("<I", len(first)) + first
    body += b"data" + struct.pack("<I", len(second)) + second
    payload = b"RIFF" + struct.pack("<I", len(body)) + body
    host = host_values(payload, "wav")
    loaded = load_wav(payload, None)
    assert_same_bytes(loaded, host)
    # The current host keeps the last data chunk.
    assert host.tolist() == [3.0, 4.0]


def test_hdf5_and_unknown_format_are_refused():
    from spike_loaders import load_hdf5, loader_for_format

    with pytest.raises(LoadError, match="HDF5"):
        load_hdf5(b"not-hdf5", None)
    with pytest.raises(LoadError, match="unsupported source format"):
        loader_for_format("fits")
