#!/usr/bin/env python3
"""Run the desktop client's fetch of an avatar package against the real test engine.

`soyeht-client`'s `avatar_package_engine` test starts the supervisor and the engine with the test hooks
(`SOYEHT_TEST_AVATAR_BUILDER` makes the engine build a small package with a stand-in program), has the
engine build an avatar and fetches the package over the wire while plain requests run on the same
connection. It does nothing without `SOYEHT_TEST_BIN_DIR`, so a plain `cargo test` of the desktop
passes it without having run it: this runs it with the programs of `e2e.stage_programs`, and passes
only when the test printed `FETCHED` and cargo says one test passed. It is a step of the desktop
area, so a change to the desktop client runs it.
"""
import argparse
import os
import re
import subprocess
import sys
from pathlib import Path

import e2e

PROGRAMS = ("soyeht-ptyd", e2e.TEST_ENGINE)
BIN_DIR_ENV = "SOYEHT_TEST_BIN_DIR"
COMMAND = [
    "cargo", "test", "--locked", "--manifest-path", str(e2e.ROOT / "apps/desktop/Cargo.toml"),
    "-p", "soyeht-client", "--test", "avatar_package_engine", "--", "--nocapture",
]


def passed_once(output: str) -> bool:
    """Whether the test ran, printed `FETCHED` once (alone on its line, or after the name of the test when one thread runs them), and cargo says one test passed and none failed."""
    ran = re.search(r"(?m)^test result: ok\. 1 passed; 0 failed", output)
    return bool(ran) and len(re.findall(r"(?m)\bFETCHED$", output)) == 1


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir", type=Path, default=e2e.ROOT / "engine/target/debug")
    args = parser.parse_args()
    binaries = args.bin_dir.resolve()
    e2e.require_binaries(binaries, PROGRAMS, "build the engine programs (the workspace and the test engine) before this test")
    staged = tuple(map(e2e.executable, PROGRAMS))
    programs = e2e.stage_programs(binaries, staged) if e2e.MACOS else binaries
    run = subprocess.run(COMMAND, env={**os.environ, BIN_DIR_ENV: str(programs)}, stdin=subprocess.DEVNULL,
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    sys.stdout.write(run.stdout)
    if run.returncode:
        return run.returncode
    if not passed_once(run.stdout):
        print("e2e_package_fetch: the test did not run once and fetch the package", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
