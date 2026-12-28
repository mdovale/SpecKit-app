#!/usr/bin/env python3
"""Serve the Web prototype on 127.0.0.1 and accept scratch POSTs."""

from __future__ import annotations

import argparse
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


class Handler(SimpleHTTPRequestHandler):
    scratch_report: Path
    scratch_session: Path
    calibrated_session: Path | None
    native_session: Path | None

    def end_headers(self) -> None:
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

    def do_POST(self) -> None:
        length = int(self.headers.get("Content-Length", "0"))
        body = self.rfile.read(length)
        if self.path == "/report":
            self.scratch_report.parent.mkdir(parents=True, exist_ok=True)
            self.scratch_report.write_bytes(body)
            self._ok(b'{"ok":true}')
            return
        if self.path == "/session":
            self.scratch_session.parent.mkdir(parents=True, exist_ok=True)
            self.scratch_session.write_bytes(body)
            self._ok(b'{"ok":true}')
            return
        if self.path == "/session-calibrated":
            if self.calibrated_session is None:
                self.send_error(404, "calibrated session path is not set")
                return
            self.calibrated_session.parent.mkdir(parents=True, exist_ok=True)
            self.calibrated_session.write_bytes(body)
            self._ok(b'{"ok":true}')
            return
        if self.path == "/png":
            path = self.scratch_report.parent / "browser-figure-scale2.png"
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(body)
            self._ok(b'{"ok":true}')
            return
        self.send_error(404, "unknown POST path")

    def do_HEAD(self) -> None:
        if self.path.split("?", 1)[0] == "/native-numpy.speckitsession":
            if self.native_session and self.native_session.is_file():
                data = self.native_session.read_bytes()
                self.send_response(200)
                self.send_header("Content-Type", "application/octet-stream")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                return
            self.send_error(404, "native session is not present")
            return
        super().do_HEAD()

    def do_GET(self) -> None:
        if self.path.split("?", 1)[0] == "/native-numpy.speckitsession":
            if self.native_session and self.native_session.is_file():
                data = self.native_session.read_bytes()
                self.send_response(200)
                self.send_header("Content-Type", "application/octet-stream")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)
                return
            self.send_error(404, "native session is not present")
            return
        super().do_GET()

    def _ok(self, payload: bytes) -> None:
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def log_message(self, fmt: str, *args) -> None:
        stream = __import__("sys").stderr
        stream.write("webhost: " + (fmt % args) + "\n")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", required=True, type=Path)
    parser.add_argument("--report", required=True, type=Path)
    parser.add_argument("--session", required=True, type=Path)
    parser.add_argument("--calibrated-session", type=Path)
    parser.add_argument("--native-session", type=Path)
    parser.add_argument("--port", type=int, default=8765)
    args = parser.parse_args()

    Handler.scratch_report = args.report
    Handler.scratch_session = args.session
    Handler.calibrated_session = args.calibrated_session
    Handler.native_session = args.native_session

    def factory(*factory_args, **factory_kwargs):
        return Handler(*factory_args, directory=str(args.root), **factory_kwargs)

    server = ThreadingHTTPServer(("127.0.0.1", args.port), factory)
    print(f"serving {args.root} on http://127.0.0.1:{args.port}/", flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
