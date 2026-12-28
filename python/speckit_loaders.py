"""Load one channel from source bytes as float64.

The exported script checks the file SHA-256 first. These loaders only
return the samples. A loader may accept a file the host refuses, because
that checksum check runs first. Each format's loader and helpers can be
copied into a standalone script.
"""

from __future__ import annotations

import csv
import inspect
import io

import numpy as np


class LoadError(Exception):
    """The file cannot be loaded as the requested channel."""


def load_npy(payload: bytes, channel: str | None) -> np.ndarray:
    """Return one channel from a NumPy ``.npy`` array.

    Parameters
    ----------
    payload : bytes
        File bytes.
    channel : str or None
        ``None`` or ``"0"`` for a 1-D array. A column index as text for a
        2-D array.

    Returns
    -------
    ndarray
        1-D float64 samples.
    """
    return _column(np.load(io.BytesIO(payload), allow_pickle=False), channel)


def load_npz(payload: bytes, channel: str | None) -> np.ndarray:
    """Return one channel from a NumPy ``.npz`` archive.

    Parameters
    ----------
    payload : bytes
        File bytes.
    channel : str or None
        Member name, or ``stem/column`` for a 2-D member. ``None`` is
        allowed only when the archive has one member.

    Returns
    -------
    ndarray
        1-D float64 samples.
    """
    with np.load(io.BytesIO(payload), allow_pickle=False) as archive:
        names = list(archive.files)
        if channel is None:
            if len(names) != 1:
                raise LoadError("unknown channel '(none)'")
            return _column(archive[names[0]], None)
        key = _npz_key(names, channel)
        column = None
        if key is None and "/" in channel:
            stem, column = channel.rsplit("/", 1)
            key = _npz_key(names, stem)
        if key is None:
            raise LoadError(f"unknown channel '{channel}'")
        array = archive[key]
        if column is None:
            column = None if np.asarray(array).ndim == 1 else "0"
        return _column(array, column)


def load_csv(payload: bytes, channel: str | None, header: str = "detect") -> np.ndarray:
    """Return one column from a comma-separated table.

    Parameters
    ----------
    payload : bytes
        UTF-8 file bytes. A leading byte-order mark is ignored.
    channel : str or None
        Column name or index as text. ``None`` is allowed only for one
        column.
    header : str, optional
        ``present``, ``absent`` or ``detect``. ``detect`` takes a first row
        with a non-numeric cell as the header. Defaults to ``detect``.

    Returns
    -------
    ndarray
        1-D float64 samples.
    """
    return _table(payload, channel, ",", header)


def load_tsv(payload: bytes, channel: str | None, header: str = "detect") -> np.ndarray:
    """Return one column from a tab-separated table.

    Parameters
    ----------
    payload : bytes
        UTF-8 file bytes. A leading byte-order mark is ignored.
    channel : str or None
        Column name or index as text. ``None`` is allowed only for one
        column.
    header : str, optional
        ``present``, ``absent`` or ``detect``. ``detect`` takes a first row
        with a non-numeric cell as the header. Defaults to ``detect``.

    Returns
    -------
    ndarray
        1-D float64 samples.
    """
    return _table(payload, channel, "\t", header)


def load_wav(payload: bytes, channel: str | None) -> np.ndarray:
    """Return one WAV channel as stored integer or float values.

    Parameters
    ----------
    payload : bytes
        RIFF/WAVE file bytes.
    channel : str or None
        ``None`` for a mono file. A channel index as text otherwise.

    Returns
    -------
    ndarray
        1-D float64 samples. Integer PCM keeps the stored integer values.
    """
    audio_format, n_channels, bits, data = _wav_chunks(payload)
    frames = _wav_frames(data, n_channels, audio_format, bits)
    if channel is None:
        if n_channels != 1:
            raise LoadError("unknown channel '(none)'")
        index = 0
    else:
        index = int(channel)
    return np.asarray(frames[:, index], dtype=np.float64)


def loader_for_format(fmt: str):
    """Return the loader that reads ``fmt``.

    Parameters
    ----------
    fmt : str
        ``npy``, ``npz``, ``csv``, ``tsv`` or ``wav``.

    Returns
    -------
    callable
        Loader ``(payload, channel) -> ndarray``.
    """
    loaders = {
        "npy": load_npy,
        "npz": load_npz,
        "csv": load_csv,
        "tsv": load_tsv,
        "wav": load_wav,
    }
    if fmt not in loaders:
        raise LoadError(f"unsupported source format '{fmt}'")
    return loaders[fmt]


def exported_loader_source(fmt: str) -> str:
    """Return the source text an exported script needs for ``fmt``.

    Parameters
    ----------
    fmt : str
        ``npy``, ``npz``, ``csv``, ``tsv`` or ``wav``.

    Returns
    -------
    str
        ``LoadError`` and the functions that format needs, in dependency
        order.
    """
    names = {
        "npy": ("_column", "load_npy"),
        "npz": ("_npz_key", "_column", "load_npz"),
        "csv": ("_is_number", "_table", "load_csv"),
        "tsv": ("_is_number", "_table", "load_tsv"),
        "wav": ("_wav_chunks", "_wav_frames", "load_wav"),
    }
    if fmt not in names:
        raise LoadError(f"unsupported source format '{fmt}'")
    module = inspect.getmodule(LoadError)
    pieces = [inspect.getsource(LoadError)]
    pieces.extend(inspect.getsource(getattr(module, name)) for name in names[fmt])
    return "\n\n".join(pieces)


def export_imports(fmt: str) -> str:
    """Return the import lines the copied loader needs.

    Parameters
    ----------
    fmt : str
        ``npy``, ``npz``, ``csv``, ``tsv`` or ``wav``.

    Returns
    -------
    str
        Import block for a standalone script.
    """
    lines = {
        "npy": "import io\n\nimport numpy as np",
        "npz": "import io\n\nimport numpy as np",
        "csv": "import csv\nimport io\n\nimport numpy as np",
        "tsv": "import csv\nimport io\n\nimport numpy as np",
        "wav": "import numpy as np",
    }
    if fmt not in lines:
        raise LoadError(f"unsupported source format '{fmt}'")
    return lines[fmt]


def _npz_key(names: list[str], stem: str) -> str | None:
    if stem in names:
        return stem
    dotted = f"{stem}.npy"
    if dotted in names:
        return dotted
    return None


def _column(array: np.ndarray, channel: str | None) -> np.ndarray:
    values = np.asarray(array)
    if values.ndim == 1:
        if channel not in (None, "0"):
            raise LoadError(f"unknown channel '{channel}'")
        column = values
    elif values.ndim == 2:
        if channel is None:
            raise LoadError("unknown channel '(none)'")
        column = values[:, int(channel)]
    else:
        raise LoadError("npy arrays must be 1-D or 2-D")
    return np.asarray(column, dtype=np.float64)


def _is_number(cell: str) -> bool:
    if "_" in cell or not cell.isascii():
        return False
    try:
        float(cell)
    except ValueError:
        return False
    return True


def _table(
    payload: bytes, channel: str | None, delimiter: str, header: str
) -> np.ndarray:
    # csv.reader ends a row on \n, \r\n or a bare \r outside quotes.
    text = payload.decode("utf-8-sig")
    rows = []
    for raw in csv.reader(io.StringIO(text, newline=""), delimiter=delimiter):
        cells = [cell.strip() for cell in raw]
        if cells and any(cells):
            rows.append(cells)
    if not rows:
        raise LoadError("CSV/TSV has no rows")
    if header == "detect":
        named = not all(_is_number(cell) for cell in rows[0])
    else:
        named = header == "present"
    names = rows[0] if named else [str(i) for i in range(len(rows[0]))]
    data = rows[1:] if named else rows
    if channel is None:
        if len(names) != 1:
            raise LoadError("unknown channel '(none)'")
        index = 0
    elif channel in names:
        index = names.index(channel)
    else:
        index = int(channel)
    return np.asarray([float(row[index]) for row in data], dtype=np.float64)


def _wav_chunks(payload: bytes) -> tuple[int, int, int, bytes]:
    if payload[0:4] != b"RIFF" or payload[8:12] != b"WAVE":
        raise LoadError("file is not a RIFF/WAVE file")
    offset, fmt, data = 12, None, None
    while offset + 8 <= len(payload):
        ident = payload[offset : offset + 4]
        size = int.from_bytes(payload[offset + 4 : offset + 8], "little")
        chunk = payload[offset + 8 : offset + 8 + size]
        if ident == b"fmt ":
            audio_format = int.from_bytes(chunk[0:2], "little")
            channels = int.from_bytes(chunk[2:4], "little")
            bits = int.from_bytes(chunk[14:16], "little")
            if audio_format == 0xFFFE:
                audio_format = int.from_bytes(chunk[24:26], "little")
            fmt = (audio_format, channels, bits)
        elif ident == b"data":
            data = chunk
        offset += 8 + size + (size % 2)
    if fmt is None or data is None:
        raise LoadError("WAV file is missing a fmt or data chunk")
    return (*fmt, data)


def _wav_frames(data: bytes, channels: int, audio_format: int, bits: int) -> np.ndarray:
    if (audio_format, bits) == (1, 16):
        flat = np.frombuffer(data, dtype="<i2").astype(np.float64)
    elif (audio_format, bits) == (1, 24):
        raw = np.frombuffer(data, dtype=np.uint8).reshape(-1, 3)
        packed = (
            raw[:, 0].astype(np.int32)
            | (raw[:, 1].astype(np.int32) << 8)
            | (raw[:, 2].astype(np.int32) << 16)
        )
        packed = np.where(packed >= 0x800000, packed - 0x1000000, packed)
        flat = packed.astype(np.float64)
    elif (audio_format, bits) == (1, 32):
        flat = np.frombuffer(data, dtype="<i4").astype(np.float64)
    elif (audio_format, bits) == (3, 32):
        flat = np.frombuffer(data, dtype="<f4").astype(np.float64)
    elif (audio_format, bits) == (3, 64):
        flat = np.frombuffer(data, dtype="<f8").astype(np.float64)
    else:
        raise LoadError(f"WAV format {audio_format} with {bits} bits is not supported")
    return flat.reshape(-1, channels)
