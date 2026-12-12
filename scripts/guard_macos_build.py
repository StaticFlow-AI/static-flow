"""Stop our own Cargo process group before a large build exhausts the Mac."""

from contextlib import suppress
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys

# Leave room for an in-flight link and independent writers above the 30 GB floor.
RESERVE = 34 * 1024**3


def check_space(target):
    free = shutil.disk_usage(target).free
    if free < RESERVE:
        raise SystemExit(f"Stopping build with {free / 1024**3:.1f} GiB free on {target}. "
                         "Keep 30 GB free and allow headroom for linking.")


def interrupted(signum, _frame):
    raise SystemExit(128 + signum)


def main():
    target = Path(os.environ["CARGO_TARGET_DIR"])
    target.mkdir(exist_ok=True, parents=True)
    check_space(target)
    for sig in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        signal.signal(sig, interrupted)
    process = subprocess.Popen(sys.argv[1:], start_new_session=True)
    try:
        while True:
            try:
                return process.wait(timeout=0.5)
            except subprocess.TimeoutExpired:
                check_space(target)
    finally:
        if process.poll() is None:
            # Cargo can exit between the poll and the signal.
            with suppress(ProcessLookupError):
                os.killpg(process.pid, signal.SIGTERM)
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                with suppress(ProcessLookupError):
                    os.killpg(process.pid, signal.SIGKILL)
                process.wait()


if __name__ == "__main__":
    sys.exit(main())
