"""Drive one host document with the in-process SpecKit engine.

The host owns import, compute requests, save, replay and export. This
module sends those commands, passes sample bytes to ``speckit_engine``,
and writes the files the host returns.
"""

from __future__ import annotations

import argparse
import json
import sys
import uuid
from pathlib import Path

import numpy as np

_ENGINE_DIR = Path(__file__).resolve().parent.parent / "engine"
if str(_ENGINE_DIR) not in sys.path:
    sys.path.insert(0, str(_ENGINE_DIR))

import speckit_engine

SCHEMA = "speckit-request/1"
PINS_PATH = _ENGINE_DIR / "pins.json"
ARRAY_NAMES = speckit_engine.ARRAY_NAMES


class SessionError(Exception):
    """The host refused a command, or a replay did not verify."""


def wheel_sha256_from_pins() -> str:
    """Return the SpecKit wheel SHA-256 recorded in ``engine/pins.json``."""
    pins = json.loads(PINS_PATH.read_text(encoding="utf-8"))
    return pins["sha256"]


def call(document, command: dict, payload: bytes = b"") -> tuple[dict, bytes]:
    """Send one host command and return the reply object and payload.

    Parameters
    ----------
    document : speckit_host.Document
        Open host document.
    command : dict
        Command with ``op``.
    payload : bytes, optional
        Binary payload. Defaults to empty.

    Returns
    -------
    reply : dict
        Parsed reply JSON.
    payload : bytes
        Reply payload.

    Raises
    ------
    SessionError
        If the reply has ``ok`` false.
    """
    text, out = document.call(json.dumps(command, allow_nan=False), payload)
    reply = json.loads(text)
    if not reply.get("ok"):
        error = reply.get("error") or {}
        message = error.get("message") or text
        raise SessionError(message)
    return reply, bytes(out)


def describe_and_set_engine(document, wheel_sha256: str) -> dict:
    """Describe the engine and pass that record to ``set_engine``.

    Parameters
    ----------
    document : speckit_host.Document
        Open host document.
    wheel_sha256 : str
        SHA-256 of the SpecKit wheel.

    Returns
    -------
    dict
        Engine record from ``describe``.
    """
    header, _arrays = speckit_engine.handle(
        {"schema": SCHEMA, "id": 0, "op": "describe"},
        None,
        wheel_sha256,
    )
    if not header.get("ok"):
        raise SessionError(header.get("error") or "describe failed")
    call(document, {"op": "set_engine", "engine": header["engine"]})
    return header["engine"]


def run_compute(document, wheel_sha256: str) -> dict:
    """Run the calculation the host asks for and pass the reply back.

    Parameters
    ----------
    document : speckit_host.Document
        Open host document with a confirmed signal.
    wheel_sha256 : str
        SHA-256 of the SpecKit wheel.

    Returns
    -------
    dict
        Host state after the reply. A different plan digest leaves the
        replay status at ``mismatch``.
    """
    reply, samples = call(document, {"op": "compute_request"})
    values = np.frombuffer(samples, dtype="<f8")
    header, arrays = speckit_engine.handle(reply["request"], values, wheel_sha256)
    command = {"op": "accept_reply", "reply": header}
    accepted, _ = call(document, command, _pack_arrays(header, arrays))
    if not accepted["accepted"] and accepted["reason"] != "digest_mismatch":
        raise SessionError(f"the host refused the reply: {accepted['reason']}")
    return accepted["state"]


def create_session(
    document,
    source_path,
    output_path,
    *,
    storage: str,
    wheel_sha256: str,
    channel: str | None = None,
    sample_rate_hz: float | None = None,
    sample_interval_s: float | None = None,
    time_column: str | None = None,
    start_time: dict | None = None,
    csv_header: str | None = None,
    unit: str | None = None,
    gain: float | None = None,
    offset: float | None = None,
    repairs: list | None = None,
    start: int | None = None,
    stop: int | None = None,
    settings: dict | None = None,
    uncertainty: dict | None = None,
    session_id: str | None = None,
) -> dict:
    """Import a file, compute the spectrum and save a session.

    Parameters
    ----------
    document : speckit_host.Document
        Empty host document.
    source_path : path-like
        Source file.
    output_path : path-like
        Destination ``.speckitsession``.
    storage : str
        ``embedded`` or ``linked``.
    wheel_sha256 : str
        SHA-256 of the SpecKit wheel.
    channel, sample_rate_hz, sample_interval_s, time_column, start_time
        Import fields passed to ``configure_import`` when they are set.
    csv_header, unit, gain, offset, repairs
        Further import fields.
    start, stop, settings, uncertainty
        Analysis fields passed to ``set_analysis`` when they are set.
    session_id : str or None
        UUID for ``import``. A new UUID is created when this is None.

    Returns
    -------
    dict
        Host state after ``save``.
    """
    source_path = Path(source_path)
    describe_and_set_engine(document, wheel_sha256)
    call(
        document,
        {
            "op": "import",
            "session_id": session_id or str(uuid.uuid4()),
            "name": source_path.name,
            "path": str(source_path),
        },
        source_path.read_bytes(),
    )
    draft = {}
    if channel is not None:
        draft["channel"] = channel
    if sample_rate_hz is not None:
        draft["sample_rate_hz"] = sample_rate_hz
    if sample_interval_s is not None:
        draft["sample_interval_s"] = sample_interval_s
    if time_column is not None:
        draft["time_column"] = time_column
    if start_time is not None:
        draft["start_time"] = start_time
    if csv_header is not None:
        draft["csv_header"] = csv_header
    if unit is not None:
        draft["unit"] = unit
    if gain is not None:
        draft["gain"] = gain
    if offset is not None:
        draft["offset"] = offset
    if repairs is not None:
        draft["repairs"] = repairs
    if draft:
        call(document, {"op": "configure_import", **draft})
    call(document, {"op": "confirm_import"})
    analysis = {}
    if start is not None:
        analysis["start"] = start
    if stop is not None:
        analysis["stop"] = stop
    if settings is not None:
        analysis["settings"] = settings
    if uncertainty is not None:
        analysis["uncertainty"] = uncertainty
    if analysis:
        call(document, {"op": "set_analysis", **analysis})
    run_compute(document, wheel_sha256)
    command = {"op": "save", "storage": storage}
    if storage == "linked":
        command["path"] = str(source_path)
    _reply, archive = call(document, command)
    Path(output_path).write_bytes(archive)
    return call(document, {"op": "state"})[0]["state"]


def replay_session(
    document,
    session_path,
    *,
    wheel_sha256: str,
    source_path=None,
) -> dict:
    """Open a session, supply a linked source if needed, and replay.

    Parameters
    ----------
    document : speckit_host.Document
        Empty host document.
    session_path : path-like
        Saved ``.speckitsession``.
    wheel_sha256 : str
        SHA-256 of the SpecKit wheel.
    source_path : path-like or None
        Linked source file. Used when replay asks for the source.

    Returns
    -------
    dict
        ``status``, ``reasons`` and, when verified, ``comparison``.
    """
    session_path = Path(session_path)
    call(
        document,
        {"op": "open", "name": session_path.name},
        session_path.read_bytes(),
    )
    describe_and_set_engine(document, wheel_sha256)
    state = call(document, {"op": "state"})[0]["state"]
    replay = state.get("replay") or {}
    if replay.get("status") == "needs_source":
        if source_path is None:
            return {
                "status": "needs_source",
                "reasons": replay.get("reasons") or [],
                "comparison": None,
            }
        source_path = Path(source_path)
        call(
            document,
            {
                "op": "provide_source",
                "name": source_path.name,
                "path": str(source_path),
            },
            source_path.read_bytes(),
        )
        state = call(document, {"op": "state"})[0]["state"]
        replay = state.get("replay") or {}
    if replay.get("status") == "needs_engine":
        describe_and_set_engine(document, wheel_sha256)
        state = call(document, {"op": "state"})[0]["state"]
        replay = state.get("replay") or {}
    if replay.get("status") == "ready":
        state = run_compute(document, wheel_sha256)
        replay = state.get("replay") or {}
    return {
        "status": replay.get("status"),
        "reasons": replay.get("reasons") or [],
        "comparison": (state.get("result") or {}).get("comparison"),
    }


def export_session(document, fmt: str, output_path, *, scale: float = 4.0) -> Path:
    """Write one export from the open document.

    Parameters
    ----------
    document : speckit_host.Document
        Document with a current result, except for ``script`` which the
        host may still refuse.
    fmt : str
        ``png``, ``svg``, ``pdf``, ``script`` or ``npz``.
    output_path : path-like
        Destination file.
    scale : float, optional
        PNG pixels per point. Defaults to 4.

    Returns
    -------
    Path
        The written path.
    """
    output_path = Path(output_path)
    if fmt in ("png", "svg", "pdf"):
        command = {"op": "export", "format": fmt}
        if fmt == "png":
            command["scale"] = scale
        _reply, payload = call(document, command)
        output_path.write_bytes(payload)
        return output_path
    if fmt == "script":
        _reply, payload = call(document, {"op": "export_script"})
        output_path.write_bytes(payload)
        return output_path
    if fmt == "npz":
        reply, _payload = call(document, {"op": "table"})
        arrays = {}
        for column in reply["columns"]:
            values = [
                np.nan if value is None else float(value) for value in column["values"]
            ]
            arrays[column["name"]] = np.asarray(values, dtype="<f8")
        np.savez(output_path, **arrays)
        return output_path
    raise SessionError(f"unknown export format {fmt!r}")


def _pack_arrays(header: dict, arrays: dict) -> bytes:
    chunks = []
    for name, _count in header.get("arrays") or []:
        chunks.append(np.ascontiguousarray(arrays[name], dtype="<f8").tobytes())
    return b"".join(chunks)


def _add_import_args(parser: argparse.ArgumentParser) -> None:
    parser.add_argument("--channel", default=None)
    parser.add_argument("--sample-rate-hz", type=float, default=None)
    parser.add_argument("--sample-interval-s", type=float, default=None)
    parser.add_argument("--time-column", default=None)
    parser.add_argument(
        "--csv-header", default=None, choices=("detect", "present", "absent")
    )
    parser.add_argument("--unit", default=None)
    parser.add_argument("--gain", type=float, default=None)
    parser.add_argument("--offset", type=float, default=None)
    parser.add_argument("--start", type=int, default=None)
    parser.add_argument("--stop", type=int, default=None)
    parser.add_argument("--jdes", type=int, default=None)
    parser.add_argument("--kdes", type=int, default=None)
    parser.add_argument("--win", default=None)
    parser.add_argument("--psll", type=float, default=None)
    parser.add_argument("--olap", default=None)
    parser.add_argument("--order", type=int, default=None)
    parser.add_argument("--scheduler", default=None)
    parser.add_argument(
        "--repair",
        action="append",
        default=None,
        help="repair kind; the only kind is interpolate_nonfinite",
    )


def _settings_from_args(args) -> dict | None:
    settings = {}
    mapping = {
        "jdes": "Jdes",
        "kdes": "Kdes",
        "win": "win",
        "psll": "psll",
        "order": "order",
        "scheduler": "scheduler",
    }
    for attr, key in mapping.items():
        value = getattr(args, attr)
        if value is not None:
            settings[key] = value
    if args.olap is not None:
        settings["olap"] = args.olap if args.olap == "default" else float(args.olap)
    return settings or None


def _repairs_from_args(args) -> list | None:
    if not args.repair:
        return None
    return [{"kind": kind} for kind in args.repair]


def main(argv: list[str] | None = None) -> int:
    """Run ``create``, ``replay`` or ``export``.

    Parameters
    ----------
    argv : list of str or None
        Command-line arguments. Defaults to ``sys.argv[1:]``.

    Returns
    -------
    int
        0 on success, 1 when replay reports a mismatch or the host refuses
        a command.
    """
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--wheel-sha256", default=None)
    parser.add_argument("--max-decoded-values", type=int, default=None)
    sub = parser.add_subparsers(dest="command", required=True)

    create = sub.add_parser("create", help="import, compute and save")
    create.add_argument("source")
    create.add_argument("--out", required=True)
    create.add_argument("--storage", required=True, choices=("embedded", "linked"))
    _add_import_args(create)

    replay = sub.add_parser("replay", help="open, recompute and compare")
    replay.add_argument("session")
    replay.add_argument("--source", default=None)

    export = sub.add_parser("export", help="write png, svg, pdf, script or npz")
    export.add_argument("session")
    export.add_argument(
        "--format",
        required=True,
        choices=("png", "svg", "pdf", "script", "npz"),
    )
    export.add_argument("--out", required=True)
    export.add_argument("--source", default=None)
    export.add_argument("--scale", type=float, default=4.0)

    args = parser.parse_args(argv)
    wheel = args.wheel_sha256 or wheel_sha256_from_pins()
    import speckit_host

    document = speckit_host.Document(max_decoded_values=args.max_decoded_values)
    try:
        if args.command == "create":
            create_session(
                document,
                args.source,
                args.out,
                storage=args.storage,
                wheel_sha256=wheel,
                channel=args.channel,
                sample_rate_hz=args.sample_rate_hz,
                sample_interval_s=args.sample_interval_s,
                time_column=args.time_column,
                csv_header=args.csv_header,
                unit=args.unit,
                gain=args.gain,
                offset=args.offset,
                repairs=_repairs_from_args(args),
                start=args.start,
                stop=args.stop,
                settings=_settings_from_args(args),
            )
            return 0
        if args.command == "replay":
            result = replay_session(
                document,
                args.session,
                wheel_sha256=wheel,
                source_path=args.source,
            )
            print(json.dumps(result, allow_nan=False))
            return 0 if result.get("status") == "verified" else 1
        session_path = Path(args.session)
        call(
            document,
            {"op": "open", "name": session_path.name},
            session_path.read_bytes(),
        )
        describe_and_set_engine(document, wheel)
        state = call(document, {"op": "state"})[0]["state"]
        replay_state = state.get("replay") or {}
        if replay_state.get("status") == "needs_source":
            if args.source is None:
                raise SessionError("this linked session needs --source")
            source_path = Path(args.source)
            call(
                document,
                {
                    "op": "provide_source",
                    "name": source_path.name,
                    "path": str(source_path),
                },
                source_path.read_bytes(),
            )
        state = call(document, {"op": "state"})[0]["state"]
        if (state.get("replay") or {}).get("status") == "ready":
            run_compute(document, wheel)
        export_session(document, args.format, args.out, scale=args.scale)
        return 0
    except SessionError as error:
        print(str(error), file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
