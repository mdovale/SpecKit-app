"""Write the Mac or native reference arrays for the Windows parity check."""

from __future__ import annotations

import argparse
from pathlib import Path

import numpy as np
from speckit import SpectrumAnalyzer

SETTINGS = {
    "Jdes": 40,
    "Kdes": 10,
    "win": "kaiser",
    "psll": 200,
    "order": 0,
    "olap": 0.5,
    "scheduler": "vectorized_ltf",
}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    samples = np.random.default_rng(0).standard_normal(8000)
    analyzer = SpectrumAnalyzer(samples, fs=20.0, **SETTINGS)
    result = analyzer.compute()
    index = len(result.f) // 2
    frequency = float(result.f[index])
    length = int(analyzer.spectral_plan().L[index])
    single = analyzer.compute_single_bin(frequency, L=length)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    np.savez(
        args.output,
        x=samples.astype("<f8"),
        f=result.f,
        nu=result.nu,
        asd=result.asd,
        asd_dev=result.asd_dev,
        asd_emp_dev=result.asd_emp_dev,
        sb_f=np.asarray(single.f),
        sb_nu=np.asarray(single.nu),
        sb_asd=np.asarray(single.asd),
        sb_asd_dev=np.asarray(single.asd_dev),
        sb_asd_emp_dev=np.asarray(single.asd_emp_dev),
        freq=np.array([frequency]),
        L=np.array([length], dtype=np.int64),
        digest=np.array([analyzer.spectral_plan().digest()]),
    )
    print(analyzer.spectral_plan().digest())
    print(frequency, length)


if __name__ == "__main__":
    main()
