#!/usr/bin/env python3
"""Verify that switching host binaries reuses the same Cargo library files."""

import argparse
import json
from pathlib import Path
import subprocess
import time

BUILD = Path(__file__).with_name("build_host.sh").resolve()
REQUIRED = {"static_flow_lance", "lance", "lancedb", "arrow_array", "datafusion"}


def artifacts(messages, binary):
    libraries = {}
    binaries = set()
    success = False
    for line in messages:
        if not line.startswith("{"):
            continue
        event = json.loads(line)
        if event["reason"] == "build-finished":
            success = event["success"]
        if event["reason"] != "compiler-artifact":
            continue
        target = event["target"]
        name = target["name"]
        if "bin" in target["kind"]:
            binaries.add(name)
        if not {"lib", "rlib", "proc-macro"}.intersection(target["kind"]):
            continue
        if name == "static_flow_lance" or name.startswith(("lance", "arrow", "datafusion")):
            key = (name, event["package_id"], tuple(sorted(event["filenames"])))
            libraries[key] = event["fresh"]
    missing = REQUIRED - {key[0] for key in libraries}
    if not success or binaries != {binary} or missing:
        raise SystemExit(f"Incomplete Cargo output for {binary}, binaries={binaries}, missing={missing}")
    return libraries


def verify_switch(previous, current):
    changed = {key[0] for key in previous.keys() ^ current.keys()}
    rebuilt = {key[0] for key, fresh in current.items() if not fresh}
    if changed or rebuilt:
        raise SystemExit(f"Storage artifacts changed {sorted(changed)} or rebuilt {sorted(rebuilt)}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--release", action="store_true", help="Check the release-backend profile")
    args = parser.parse_args()
    previous = None
    for target, binary in (("cli", "sf-cli"), ("backend", "static-flow-backend"), ("cli", "sf-cli")):
        command = [BUILD, target, "--json"]
        if args.release:
            command.append("--release")
        start = time.monotonic()
        result = subprocess.run(command, stdout=subprocess.PIPE, text=True, check=True)
        current = artifacts(result.stdout.splitlines(), binary)
        if previous is not None:
            verify_switch(previous, current)
        print(f"{binary} in {time.monotonic() - start:.2f}s, "
              f"{sum(current.values())}/{len(current)} storage artifacts fresh", flush=True)
        previous = current


if __name__ == "__main__":
    main()
