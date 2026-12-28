"""Paths for the product Python tests."""

from __future__ import annotations

import os
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ENGINE = ROOT.parent / "engine"
LIB = Path(os.environ.get("SPECKIT_HOST_LIB", "/private/tmp/speckit-app-m1/python-lib"))

for path in (str(LIB), str(ROOT), str(ENGINE), str(Path(__file__).resolve().parent)):
    if path not in sys.path:
        sys.path.insert(0, path)
