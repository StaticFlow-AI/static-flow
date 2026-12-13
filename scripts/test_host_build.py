"""Check host build commands without installing Rust or compiling dependencies."""

import json
import os
from pathlib import Path
import signal
import subprocess
import tempfile
import tomllib
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from check_host_reuse import BUILD, REQUIRED, artifacts, verify_switch
from guard_macos_build import RESERVE, main as guarded_build


class HostBuildTests(unittest.TestCase):
    def test_shared_package_selection_and_profiles(self):
        with tempfile.TemporaryDirectory() as tmp:
            # No Cargo invocation here. The fake records the exact argv seen by rustup.
            mock = Path(tmp) / "rustup"
            mock.write_text('#!/bin/sh\nprintf "%s\\n" "$@"\n')
            mock.chmod(0o755)
            # Argument selection should be independent of the host volume.
            # The separate guard test covers the Mac stop and refusal paths.
            platform = Path(tmp) / "uname"
            platform.write_text("#!/bin/sh\nprintf 'Linux\\n'\n")
            platform.chmod(0o755)
            env = dict(os.environ, PATH=tmp + os.pathsep + os.environ["PATH"],
                       CARGO_TARGET_DIR=str(Path(tmp) / "test cache"), CARGO_BUILD_JOBS="2",
                       BACKEND_DEFAULT_FEATURES="1", BACKEND_FEATURES="")
            channel = tomllib.loads((BUILD.parents[1] / "rust-toolchain.toml").read_text())["toolchain"]["channel"]

            def arguments(*args):
                return subprocess.check_output([BUILD, *args], env=env, cwd=tmp, text=True).splitlines()

            common = ["run", channel, "cargo", "build", "--locked", "--jobs", "2",
                      "-p", "static-flow-lance", "-p", "sf-cli", "-p", "static-flow-backend"]
            cli = ["--bin", "sf-cli"]
            backend = ["--bin", "static-flow-backend"]
            for flags, profile in [([], []), (["--release"], ["--profile", "release-backend"])]:
                for mode, output in [("libs", ["--lib"]), ("cli", cli), ("backend", backend),
                                     ("both", cli + backend)]:
                    self.assertEqual(arguments(mode, *flags), common + profile + output)
            self.assertEqual(arguments("cli", "--json"),
                             common + ["--message-format=json-render-diagnostics"] + cli)
            env.update(BACKEND_DEFAULT_FEATURES="0", BACKEND_FEATURES="local-media")
            self.assertEqual(arguments("backend"), common + ["--no-default-features", "--features",
                                                               "local-media"] + backend)

    def test_ci_wrapper_only_caches_engine_packages(self):
        wrapper = BUILD.with_name("ci_lance_cache.sh")
        with tempfile.TemporaryDirectory() as tmp:
            mock = Path(tmp) / "sccache"
            mock.write_text('#!/bin/sh\nprintf "cache "\nexec "$@"\n')
            mock.chmod(0o755)
            env = dict(os.environ, GITHUB_WORKSPACE=tmp, SCCACHE_PATH=str(mock))
            cached = ["deps/lance/rust/lance-index", "deps/lancedb/rust/lancedb", "crates/lance-storage"]
            direct = ["deps/pingora", "deps/lance-other", "crates/backend", "registry/arrow"]
            for package in cached + direct:
                env["CARGO_MANIFEST_DIR"] = str(Path(tmp) / package)
                output = subprocess.check_output([wrapper, "printf", "%s", "rustc args"],
                                                 text=True, env=env)
                self.assertEqual(output, "cache rustc args" if package in cached else "rustc args")

    def test_cache_check_requires_identical_paths_and_fresh_outputs(self):
        key = ("lancedb", "lancedb", ("a.rlib",))
        warm = {key: True}
        verify_switch({key: False}, warm)
        with self.assertRaises(SystemExit):
            verify_switch(warm, {key: False})
        with self.assertRaises(SystemExit):
            verify_switch(warm, {("lancedb", "lancedb", ("b.rlib",)): True})

    def test_reuse_report_requires_a_complete_host_build(self):
        def event(name, kind):
            return json.dumps({"reason": "compiler-artifact", "package_id": name,
                               "target": {"name": name, "kind": [kind]},
                               "filenames": [name], "fresh": True})

        libs = [event(name, "lib") for name in sorted(REQUIRED)]
        cli = event("sf-cli", "bin")
        done = json.dumps({"reason": "build-finished", "success": True})
        output = [*libs, cli, done]
        self.assertEqual(len(artifacts(output, "sf-cli")), len(REQUIRED))
        for incomplete in (output[1:], output[:-1], [*libs, done],
                           [*libs, cli, event("static-flow-backend", "bin"), done]):
            with self.assertRaises(SystemExit):
                artifacts(incomplete, "sf-cli")

    def test_disk_guard_stops_before_the_floor(self):
        with (
            tempfile.TemporaryDirectory() as target,
            patch.dict(os.environ, CARGO_TARGET_DIR=target),
            patch("guard_macos_build.shutil.disk_usage") as usage,
            patch("guard_macos_build.subprocess.Popen") as spawn,
            patch("guard_macos_build.os.killpg") as stop,
        ):
            usage.return_value.free = RESERVE - 1
            with self.assertRaises(SystemExit):
                guarded_build()
            spawn.assert_not_called()

            child = spawn.return_value
            child.poll.return_value = None
            child.wait.side_effect = [subprocess.TimeoutExpired("cargo", 0.5), 0]
            usage.side_effect = [SimpleNamespace(free=RESERVE + 1), usage.return_value]
            with self.assertRaises(SystemExit):
                guarded_build()
            self.assertTrue(spawn.call_args.kwargs["start_new_session"])
            stop.assert_called_once_with(child.pid, signal.SIGTERM)


if __name__ == "__main__":
    unittest.main()
