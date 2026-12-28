#!/usr/bin/env python3
"""Serve the static Web site on 127.0.0.1 with a strict CSP."""

from __future__ import annotations

import argparse
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlparse

CSP = (
    "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; "
    "worker-src 'self'; connect-src 'self'; img-src 'self' blob:; "
    "style-src 'self'; font-src 'self'; base-uri 'none'; form-action 'none'"
)


class Handler(SimpleHTTPRequestHandler):
    scratch: Path | None
    allow_post: bool

    def end_headers(self) -> None:
        self.send_header("Content-Security-Policy", CSP)
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        super().end_headers()

    def do_POST(self) -> None:
        if not self.allow_post:
            self.send_error(405, "POST is accepted only when the check flag is set")
            return
        parsed = urlparse(self.path)
        length = int(self.headers.get("Content-Length", "0"))
        body = self.rfile.read(length)
        if parsed.path == "/report":
            path = self.scratch / "report.json"
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(body)
            self._ok(b'{"ok":true}')
            return
        if parsed.path == "/artifact":
            name = parse_qs(parsed.query).get("name", [""])[0]
            if not name or "/" in name or "\\" in name or name in {".", ".."}:
                self.send_error(400, "artifact name must be a single file name")
                return
            path = self.scratch / "exchange" / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(body)
            self._ok(b'{"ok":true}')
            return
        self.send_error(404, "unknown POST path")

    def _ok(self, payload: bytes) -> None:
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def log_message(self, fmt: str, *args) -> None:
        stream = __import__("sys").stderr
        stream.write("web: " + (fmt % args) + "\n")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", required=True, type=Path)
    parser.add_argument("--port", type=int, default=8765)
    parser.add_argument(
        "--check",
        action="store_true",
        help="accept POST of the check report and exported artifacts",
    )
    parser.add_argument("--scratch", type=Path, default=None)
    args = parser.parse_args()
    if args.check and args.scratch is None:
        raise SystemExit("POST checks need --scratch for the report and artifacts")
    Handler.scratch = args.scratch
    Handler.allow_post = bool(args.check)

    def factory(*factory_args, **factory_kwargs):
        return Handler(*factory_args, directory=str(args.root), **factory_kwargs)

    server = ThreadingHTTPServer(("127.0.0.1", args.port), factory)
    print(f"serving {args.root} on http://127.0.0.1:{args.port}/", flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
