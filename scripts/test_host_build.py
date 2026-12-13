"""Check host build commands without installing Rust or compiling dependencies."""

import json
import os
from pathlib import Path
import signal
import subprocess
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from check_host_reuse import BUILD, REQUIRED, artifacts, verify_switch
from ci_affected import STORAGE, dependents_closure, workspace_graph
from guard_macos_build import RESERVE, build_volumes, main as guarded_build


class HostBuildTests(unittest.TestCase):
    def test_shared_package_selection_and_profiles(self):
        with tempfile.TemporaryDirectory() as tmp:
            # Record the PATH Cargo invocation without building any code.
            mock = Path(tmp) / "cargo"
            mock.write_text(
                '#!/bin/sh\n'
                'if [ "$1" = -V ]; then echo "$MOCK_CARGO_VERSION"; exit 0; fi\n'
                'test -z "$CARGO_TARGET_DIR$CARGO_BUILD_TARGET_DIR$CARGO_BUILD_BUILD_DIR" || exit 1\n'
                'if [ -n "$CARGO_PROFILE_RELEASE_BACKEND_LTO" ]; then\n'
                '  echo "$CARGO_PROFILE_RELEASE_BACKEND_LTO/$CARGO_BUILD_GC_MAX_SIZE"\n'
                'fi\n'
                'printf "%s\\n" "$@"\n'
            )
            mock.chmod(0o755)
            # Argument selection should be independent of the host volume.
            # The separate guard test covers the Mac stop and refusal paths.
            platform = Path(tmp) / "uname"
            platform.write_text("#!/bin/sh\nprintf 'Linux\\n'\n")
            platform.chmod(0o755)
            env = dict(os.environ, PATH=tmp + os.pathsep + os.environ["PATH"],
                       CARGO_TARGET_DIR="old", CARGO_BUILD_TARGET_DIR="old", CARGO_BUILD_BUILD_DIR="old",
                       CARGO_BUILD_JOBS="2", MOCK_CARGO_VERSION="cargo 1.100.1",
                       BACKEND_DEFAULT_FEATURES="1", BACKEND_FEATURES="")
            env.pop("CARGO_PROFILE_RELEASE_BACKEND_LTO", None)
            env.pop("CARGO_BUILD_GC_MAX_SIZE", None)

            def arguments(*args):
                return subprocess.check_output([BUILD, *args], env=env, cwd=tmp, text=True).splitlines()

            common = ["build", "--locked", "--jobs", "2",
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
            platform.write_text("#!/bin/sh\nprintf 'Darwin\\n'\n")
            rejected = subprocess.run([BUILD, "cli"], env=env, cwd=tmp, text=True, capture_output=True)
            self.assertNotEqual(rejected.returncode, 0)
            self.assertIn("huacnlee/cargo", rejected.stderr)

            # Simulate the Mac even on low-disk Linux runners. The guard has
            # its own test below. Keep the actual launcher and Cargo arguments.
            for name, body in {
                "rustc": 'echo "$PWD"',
                "python3": 'test "$1" = -B && test "$(basename "$2")" = guard_macos_build.py || exit 1\n'
                           'shift 2\nexec "$@"',
            }.items():
                shim = Path(tmp) / name
                shim.write_text(f"#!/bin/sh\n{body}\n")
                shim.chmod(0o755)
            env.update(MOCK_CARGO_VERSION="cargo (huacnlee/cargo fixture)",
                       BACKEND_DEFAULT_FEATURES="1", BACKEND_FEATURES="")
            release = common + ["--profile", "release-backend"]
            self.assertEqual(arguments("both", "--release"),
                             ["thin/16 GiB"] + release + cli + ["thin/16 GiB"] + release + backend)
            env.update(CARGO_PROFILE_RELEASE_BACKEND_LTO="fat", CARGO_BUILD_GC_MAX_SIZE="8 GiB")
            self.assertEqual(arguments("cli", "--release"), ["fat/8 GiB"] + release + cli)

    def test_release_build_selects_storage_in_only_one_profile(self):
        plan = subprocess.check_output(["make", "-n", "build"], cwd=BUILD.parent.parent, text=True)
        self.assertIn("scripts/build_host.sh both --release", plan)
        self.assertIn("scripts/build_frontend_selfhosted.sh", plan)
        [args] = [line.split() for line in plan.splitlines() if "local_build.sh cargo build" in line]
        self.assertNotIn("--workspace", args)
        services = {args[i + 1] for i, arg in enumerate(args) if arg == "-p"}
        self.assertEqual(services, {"staticflow-pingora-gateway", "static-flow-media"})
        _, deps = workspace_graph()
        self.assertTrue(services.isdisjoint(dependents_closure({STORAGE}, deps)))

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
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            with patch.dict(os.environ, CARGO_HOME=str(root / ".cargo")), patch.object(Path, "cwd", return_value=root):
                self.assertEqual(list(build_volumes()), [root])
                self.assertFalse(list(root.iterdir()))

        with (
            patch("guard_macos_build.build_volumes", return_value=[Path("/checkout"), Path("/cache")]),
            patch("guard_macos_build.shutil.disk_usage") as usage,
            patch("guard_macos_build.subprocess.Popen") as spawn,
            patch("guard_macos_build.os.killpg") as stop,
        ):
            enough = SimpleNamespace(free=RESERVE + 1)
            low = SimpleNamespace(free=RESERVE - 1)
            usage.side_effect = [enough, low]
            with self.assertRaises(SystemExit):
                guarded_build()
            spawn.assert_not_called()
            usage.assert_called_with(Path("/cache"))

            child = spawn.return_value
            child.poll.return_value = None
            child.wait.side_effect = [subprocess.TimeoutExpired("cargo", 0.5), 0]
            usage.side_effect = [enough, enough, low]
            with self.assertRaises(SystemExit):
                guarded_build()
            self.assertTrue(spawn.call_args.kwargs["start_new_session"])
            stop.assert_called_once_with(child.pid, signal.SIGTERM)


if __name__ == "__main__":
    unittest.main()
