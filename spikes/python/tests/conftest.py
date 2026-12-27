"""Shared paths and the fixture settings for the Python session prototype."""

from __future__ import annotations

import os
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
ENGINE = ROOT.parent / "engine"


def _input_path(name: str) -> Path:
    value = os.environ.get(name)
    if not value:
        pytest.exit(f"set {name}; README.md lists the inputs", returncode=2)
    return Path(value)


LIB = _input_path("SPIKE_PYTHON_LIB")
EXCHANGE = _input_path("SPIKE_EXCHANGE")
WHEEL = _input_path("SPECKIT_WHEEL")
PIN314 = _input_path("SPECKIT_PIN314")
PIN314NP = _input_path("SPECKIT_PIN314NP")

for path in (str(LIB), str(ROOT), str(ENGINE), str(Path(__file__).resolve().parent)):
    if path not in sys.path:
        sys.path.insert(0, path)

DIGEST = "8d2f75b3afe7c9f90e032e53cf8a4fa5abb659cb717def1325837126e8a93885"
WHEEL_SHA256 = "49aa83a0a29228cf58baed403f34a57fb25227e957bd6eba22b89949f754201d"
FIXTURE_SHA256 = "8067d1f523e897f6a25b60c561b63b0ae3c05345732ebc52839b1aa61a154378"
FONT_SHA256 = "3fdf69cabf06049ea70a00b5919340e2ce1e6d02b0cc3c4b44fb6801bd1e0d22"
SETTINGS = {
    "Jdes": 40,
    "Kdes": 10,
    "win": "kaiser",
    "psll": 200,
    "order": 0,
    "olap": 0.5,
    "scheduler": "vectorized_ltf",
}
ARRAY_NAMES = (
    "f",
    "asd",
    "asd_dev",
    "asd_emp_dev",
    "nu",
    "K",
    "band_lower",
    "band_upper",
    "one_average",
)
PARITY_ATOL = 1e-11
PARITY_RTOL = 1e-9


@pytest.fixture
def fixture_npy() -> Path:
    path = EXCHANGE / "fixture.npy"
    if not path.is_file():
        pytest.fail(f"fixture is missing: {path}")
    return path


@pytest.fixture
def layout() -> dict:
    import json

    return json.loads((EXCHANGE / "layout.json").read_text())


@pytest.fixture
def font_path() -> Path:
    import hashlib

    import matplotlib

    path = Path(matplotlib.get_data_path()) / "fonts" / "ttf" / "DejaVuSans.ttf"
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    if digest != FONT_SHA256:
        pytest.fail(f"font SHA-256 is {digest}, expected {FONT_SHA256}")
    return path
