#!/usr/bin/env python3
"""Cold-start timing for Neu Edit.

Runs the release binary several times per file, each a fresh process, and reports
the first run and the median of every milestone (ms since the harness spawned it).

    python3 -I tools/measure.py [--runs N] FILE...
"""

import argparse
import os
import shutil
import statistics
import subprocess
import tempfile
import sys
import time
from pathlib import Path

BINARY = Path(os.environ.get("NE_BINARY") or Path(__file__).resolve().parent.parent / "target" / "release" / "neuedit")


def run_once(file: str) -> dict[str, float]:
    # A private instance folder: `neuedit` would otherwise hand the file to a running Neu Edit.
    instance = tempfile.mkdtemp(prefix="ne-measure-")
    env = dict(os.environ, NE_EXIT_WHEN_READY="1", NE_INSTANCE_DIR=instance, NE_T0_NS=str(time.time_ns()))
    args = [str(BINARY), "--foreground", file]
    try:
        proc = subprocess.run(args, env=env, capture_output=True, text=True, timeout=60)
    finally:
        shutil.rmtree(instance, ignore_errors=True)
    marks = {}
    for line in proc.stdout.splitlines():
        parts = line.split()
        if len(parts) == 3 and parts[0] == "NE_MARK":
            marks[parts[1]] = float(parts[2])
    if not marks:
        print(proc.stderr[-2000:], file=sys.stderr)
    return marks


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("files", nargs="+")
    parser.add_argument("--runs", type=int, default=7)
    opts = parser.parse_args()

    if not BINARY.exists():
        sys.exit(f"build first: {BINARY} is missing")

    for file in opts.files:
        runs = []
        for _ in range(opts.runs):
            runs.append(run_once(file))
            time.sleep(0.3)
        names = []
        for marks in runs:
            names += [name for name in marks if name not in names]
        label = Path(file).name
        print(f"\n== {label} ({opts.runs} runs)")
        print(f"{'milestone':<22}{'first':>10}{'median':>10}{'min':>10}{'max':>10}")
        for name in names:
            values = [marks[name] for marks in runs if name in marks]
            first = runs[0].get(name, float("nan"))
            print(
                f"{name:<22}{first:>10.1f}{statistics.median(values):>10.1f}"
                f"{min(values):>10.1f}{max(values):>10.1f}"
            )


if __name__ == "__main__":
    main()
