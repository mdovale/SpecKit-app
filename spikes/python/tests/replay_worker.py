"""Replay one session and write a JSON report plus an array archive."""

from __future__ import annotations

import json
import sys
from pathlib import Path

import numpy as np

from spike_session import replay_session


def main(argv: list[str]) -> int:
    session, wheel, wheel_sha256, report = argv
    result = replay_session(session, wheel_path=wheel, wheel_sha256=wheel_sha256)
    payload = {
        "ok": result["ok"],
        "historical": result["historical"],
        "backend_change": result.get("backend_change"),
        "saved_backend": result["saved_backend"],
        "current_backend": result["current_backend"],
        "mismatches": result["mismatches"],
    }
    Path(report).write_text(json.dumps(payload))
    np.savez(report + ".npz", **result["arrays"])
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
