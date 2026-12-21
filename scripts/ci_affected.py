#!/usr/bin/env python3
"""Scope CI test/clippy to the crates a PR affects; skip entirely when no
first-party crate code changed.

Subcommands:
  detect      Compute mode (none|all|subset) + the per-job crate lists and
              write them to $GITHUB_OUTPUT. Stdlib-only (tomllib + git), needs
              no cargo and no submodules, so the gate job never compiles.
  run-test    `cargo test` for affected crates and their dependents. Tests
              that need LanceDB select the whole first-party workspace.
  run-clippy  `cargo clippy` for the changed crates only (frontend on the wasm
              target), or all host crates and the wasm frontend for `all`.

Crate-set rationale:
  * Tests cover the dependents closure. Storage builds use one Cargo package
    selection to keep Arrow and DataFusion features stable across changes.
  * clippy uses only the directly-changed crates -- clippy lints the code in a
    crate. A full plan covers all first-party packages.
  * Cargo.lock changes are attributed via the lock's own dependency graph
    (lock_affected_members) instead of forcing a full workspace run: only the
    members that transitively depend on a changed lock entry are seeded.
  * detect also emits disk_heavy=true|false: whether the test set pulls in a
    vendored deps/ tree (lance/datafusion etc.), so the workflow knows when
    to free runner disk before building. cache_lance selects the compiler
    cache only for tests whose dependencies include the storage engine.

Env:
  BASE_SHA, HEAD_SHA   PR base/head (or push before/after); used by `detect`.
  MODE, CRATES         use test_mode for run-test and mode for run-clippy.
  CI_AFFECTED_DRY_RUN  print decisions/commands without invoking cargo.
"""
import os
import subprocess
import sys
import tomllib
from collections import defaultdict
from pathlib import Path

from ci_changes import changed_files, member_dependencies

REPO = Path(__file__).resolve().parent.parent
FRONTEND = "static-flow-frontend"
STORAGE = "static-flow-lance"
ROOT_MANIFEST = "Cargo.toml"

# Shared build inputs, CI configuration and the five public path dependencies
# invalidate the workspace. Standalone services and optional tools have their
# own CI. A membership-only change and lockfile-only changes are handled below.
CROSS_EXACT = {
    ".github/workflows/ci.yml", "scripts/ci_changes.py", "scripts/ci_affected.py",
    "scripts/ci_rust_toolchain_channel.sh", "scripts/init_public_build_submodules.sh",
    "scripts/ci_lance_cache.sh",
    "rustfmt.toml", "rustfmt-toolchain", "clippy.toml", ".clippy.toml",
}
PUBLIC_BUILD_DEPS = (
    "deps/lance", "deps/lancedb", "deps/pingora", "deps/ffmpeg-sidecar", "deps/jieba-rs",
)


def run(cmd, **kw):
    return subprocess.run(cmd, cwd=REPO, text=True, capture_output=True, **kw)


def workspace_graph():
    """Return (dir2name, deps) parsed from Cargo.toml manifests.

    deps[crate] = set of intra-workspace crates it depends on (any dep kind,
    any target), resolved via path deps. No cargo invocation, so no
    submodules required.
    """
    workspace = tomllib.loads((REPO / "Cargo.toml").read_text())["workspace"]
    manifests = {
        m: tomllib.loads((REPO / m / "Cargo.toml").read_text()) for m in workspace["members"]
    }
    dir2name = {m: doc["package"]["name"] for m, doc in manifests.items()}
    deps = defaultdict(set)
    for member, manifest in manifests.items():
        for target in member_dependencies(workspace, member, manifest):
            if target.is_relative_to(REPO):
                rel = target.relative_to(REPO).as_posix()
                if rel in dir2name:
                    deps[dir2name[member]].add(dir2name[rel])
    return dir2name, deps


def vendored_heavy_crates(dir2name, deps):
    """Crates whose build pulls in a vendored deps/ tree (lance, lancedb,
    pingora, ffmpeg-sidecar, ...), directly or through other members.

    Building these from a cold cache is what exhausts runner disk, so the
    workflow only spends time freeing disk when the test set contains one.
    Vendored deps are recognized generically: root [workspace.dependencies]
    entries whose path points under deps/, plus direct member path deps into
    deps/.
    """
    workspace = tomllib.loads((REPO / "Cargo.toml").read_text())["workspace"]
    direct = set()
    for member, crate in dir2name.items():
        manifest = tomllib.loads((REPO / member / "Cargo.toml").read_text())
        paths = member_dependencies(workspace, member, manifest)
        if any(p.is_relative_to(REPO / "deps") for p in paths):
            direct.add(crate)
    # Propagate through the member graph: a crate is heavy when any member
    # in its forward dependency closure is.
    heavy = set()
    for crate in dir2name.values():
        stack, seen = [crate], {crate}
        while stack:
            current = stack.pop()
            if current in direct:
                heavy.add(crate)
                break
            for dep in deps.get(current, ()):
                if dep not in seen:
                    seen.add(dep)
                    stack.append(dep)
    return heavy


def is_cross_cutting(f):
    return (
        f in CROSS_EXACT
        or f.startswith(".cargo/")
        or any(f == p or f.startswith(p + "/") for p in PUBLIC_BUILD_DEPS)
        or f in {"rust-toolchain", "rust-toolchain.toml", ".gitmodules"}
    )


def _toml_at(rev, path):
    res = run(["git", "show", f"{rev}:{path}"])
    if res.returncode != 0:
        return None
    try:
        return tomllib.loads(res.stdout)
    except tomllib.TOMLDecodeError:
        return None


def added_members(base, head):
    """Scope additive member changes. Removal or any other edit needs a full run."""
    old = _toml_at(base, ROOT_MANIFEST)
    new = _toml_at(head, ROOT_MANIFEST)
    if old is None or new is None:
        return None
    before = set(old.get("workspace", {}).pop("members", []))
    after = set(new.get("workspace", {}).pop("members", []))
    if old != new or not before.issubset(after):
        return None
    return after - before


def owning_crate(f, dir2name):
    # Reviewed journals and their edit lists are compiled into the Yew app.
    if f.startswith("video/works/") and f.endswith(("/production.html", "/cuts.csv")):
        return dir2name.get("crates/frontend")
    best = None
    for d in dir2name:
        if f == d or f.startswith(d + "/"):
            if best is None or len(d) > len(best):
                best = d
    return dir2name[best] if best else None


def _lock_packages(rev):
    """Parse Cargo.lock at `rev`.

    Returns (format_version, {id: fingerprint}, {id: deps_tuple}) where
    id = (name, version, source-or-None), or None when the lock cannot be
    read/parsed at that revision.
    """
    res = run(["git", "show", f"{rev}:Cargo.lock"])
    if res.returncode != 0:
        return None
    try:
        lock = tomllib.loads(res.stdout)
    except tomllib.TOMLDecodeError:
        return None
    fingerprints, deps = {}, {}
    for p in lock.get("package", []):
        pid = (p.get("name", ""), p.get("version", ""), p.get("source"))
        dep_list = tuple(p.get("dependencies", []))
        fingerprints[pid] = (p.get("checksum"), tuple(sorted(dep_list)))
        deps[pid] = dep_list
    return lock.get("version"), fingerprints, deps


def _lock_reverse_reachable(deps, start_ids):
    """All package ids that transitively depend on any id in `start_ids`
    (inclusive), following the lock graph in reverse.

    Lock dependency strings are `name`, `name version`, or
    `name version (source)` -- the longer forms appear only when the short
    ones would be ambiguous, so matching on the provided parts is exact.
    """
    by_name = defaultdict(list)
    for pid in deps:
        by_name[pid[0]].append(pid)
    rev = defaultdict(set)
    for pid, dep_list in deps.items():
        for dep in dep_list:
            parts = dep.split()
            targets = by_name.get(parts[0], ())
            if len(parts) > 1:
                targets = [t for t in targets if t[1] == parts[1]]
            if len(parts) > 2:
                source = parts[2].strip("()")
                targets = [t for t in targets if t[2] == source]
            for target in targets:
                rev[target].add(pid)
    reached = {pid for pid in start_ids if pid in deps}
    stack = list(reached)
    while stack:
        for dependent in rev.get(stack.pop(), ()):
            if dependent not in reached:
                reached.add(dependent)
                stack.append(dependent)
    return reached


def lock_affected_members(base, head, member_names):
    """Attribute a Cargo.lock diff to the workspace members it can affect.

    A lock entry change (version bump, checksum change, dependency-edge
    change, add/remove) affects exactly the workspace members that
    transitively depend on the changed package -- the lock itself records
    that graph, so no cargo invocation is needed. Returns the affected
    member-name set, or None when attribution is unsafe (unreadable lock,
    lockfile format-version change) and the caller should fall back to the
    full workspace.
    """
    old = _lock_packages(base)
    new = _lock_packages(head)
    if old is None or new is None:
        return None
    old_format, old_fingerprints, old_deps = old
    new_format, new_fingerprints, new_deps = new
    if old_format != new_format:
        return None
    changed = old_fingerprints.keys() ^ new_fingerprints.keys()
    changed |= {
        pid
        for pid in old_fingerprints.keys() & new_fingerprints.keys()
        if old_fingerprints[pid] != new_fingerprints[pid]
    }
    affected = set()
    # Removed entries matter to the old graph's dependents, added entries to
    # the new graph's; entries changed in place matter to both. Walking both
    # graphs covers all three without classifying each id.
    for graph in (old_deps, new_deps):
        for pid in _lock_reverse_reachable(graph, changed):
            if pid[2] is None and pid[0] in member_names:
                affected.add(pid[0])
    return affected


def dependents_closure(seeds, deps):
    rev = defaultdict(set)
    for crate, ds in deps.items():
        for d in ds:
            rev[d].add(crate)
    affected, stack = set(seeds), list(seeds)
    while stack:
        for dep in rev.get(stack.pop(), ()):
            if dep not in affected:
                affected.add(dep)
                stack.append(dep)
    return affected


def affected_test_mode(crates, deps):
    storage_consumers = dependents_closure({STORAGE}, deps)
    return "subset" if storage_consumers.isdisjoint(crates) else "all"


def emit(mode, test_crates, clippy_crates, disk_heavy, *, test_mode=None):
    if test_mode is None:
        test_mode = mode
    test_s = " ".join(sorted(test_crates))
    clippy_s = " ".join(sorted(clippy_crates))
    heavy_s = "true" if disk_heavy else "false"
    cache_s = "true" if test_mode == "all" else "false"
    print(f"[detect] mode={mode}, test_mode={test_mode}")
    print(f"[detect] test_crates=[{test_s}]")
    print(f"[detect] clippy_crates=[{clippy_s}]")
    print(f"[detect] disk_heavy={heavy_s}, cache_lance={cache_s}")
    gh_out = os.environ.get("GITHUB_OUTPUT")
    if gh_out:
        with open(gh_out, "a") as f:
            f.write(
                f"mode={mode}\ntest_mode={test_mode}\ntest_crates={test_s}\n"
                f"clippy_crates={clippy_s}\ndisk_heavy={heavy_s}\ncache_lance={cache_s}\n"
            )


def detect():
    base = os.environ.get("BASE_SHA", "").strip()
    head = os.environ.get("HEAD_SHA", "").strip()
    files = changed_files(base, head)
    if files is None:
        print("[detect] base/head unresolved; falling back to full workspace.")
        return emit("all", [], [], True)
    if not files:
        return emit("none", [], [], False)

    cross_hits = {f for f in files if is_cross_cutting(f)}
    additions = added_members(base, head) if ROOT_MANIFEST in files else set()
    if additions is None:
        cross_hits.add(ROOT_MANIFEST)

    if cross_hits:
        hit = sorted(cross_hits)[:5]
        print(f"[detect] cross-cutting change(s): {hit} -> full workspace.")
        return emit("all", [], [], True)
    dir2name, deps = workspace_graph()
    if any(f.startswith("crates/") and not owning_crate(f, dir2name) for f in files):
        print("[detect] unknown crate path -> full workspace.")
        return emit("all", [], [], True)
    if not additions.issubset(dir2name):
        print("[detect] manifest differs from the checkout -> full workspace.")
        return emit("all", [], [], True)
    seeds = {dir2name[member] for member in additions}
    seeds.update(c for c in (owning_crate(f, dir2name) for f in files) if c)
    if "Cargo.lock" in files:
        # A single commit may change unrelated code and locked dependencies.
        lock_seeds = lock_affected_members(base, head, set(dir2name.values()))
        if lock_seeds is None:
            print("[detect] Cargo.lock change not attributable -> full workspace.")
            return emit("all", [], [], True)
        print(f"[detect] Cargo.lock changes map to crates: {sorted(lock_seeds)}")
        seeds |= lock_seeds
    if not seeds:
        print("[detect] no first-party crate affected (docs/vendored only).")
        return emit("none", [], [], False)
    test_crates = dependents_closure(seeds, deps)
    heavy = sorted(test_crates & vendored_heavy_crates(dir2name, deps))
    if heavy:
        print(f"[detect] vendored-heavy test crates: {heavy} -> free disk first.")
    return emit("subset", test_crates, seeds, bool(heavy),
                test_mode=affected_test_mode(test_crates, deps))


def sh(cmd):
    print("+", " ".join(cmd))
    if os.environ.get("CI_AFFECTED_DRY_RUN", "").lower() in ("1", "true"):
        return 0
    return subprocess.run(cmd, cwd=REPO).returncode


def run_test():
    mode = os.environ.get("MODE", "")
    crates = os.environ.get("CRATES", "").split()
    if mode == "none":
        print("No affected crates; skipping tests.")
        return 0
    if mode == "all":
        return sh(["cargo", "test", "--workspace", "--locked"])
    if mode != "subset" or not crates:
        raise SystemExit("invalid test plan")
    cmd = ["cargo", "test", "--locked"]
    for c in crates:
        cmd += ["-p", c]
    return sh(cmd)


def run_clippy():
    mode = os.environ.get("MODE", "")
    crates = os.environ.get("CRATES", "").split()
    if mode == "none":
        return 0
    if mode != "all" and (mode != "subset" or not crates):
        raise SystemExit("invalid Clippy plan")
    common = ["cargo", "clippy", "--locked", "--no-deps"]
    deny = ["--", "-D", "warnings"]
    host = ["--workspace", "--exclude", FRONTEND] if mode == "all" else [
        arg for name in crates if name != FRONTEND for arg in ("-p", name)
    ]
    if host:
        status = sh([*common, *host, "--all-targets", *deny])
        if status:
            return status
    if mode == "all" or FRONTEND in crates:
        return sh([*common, "-p", FRONTEND, "--target", "wasm32-unknown-unknown", *deny])
    return 0


def self_test():
    dirs, graph = workspace_graph()
    assert changed_files("", "HEAD") is None
    for file in ["scripts/ci_changes.py", "scripts/ci_affected.py", "rustfmt-toolchain",
                 "rust-toolchain.toml", ".github/workflows/ci.yml", *PUBLIC_BUILD_DEPS]:
        assert is_cross_cutting(file), file
    for file in ["README.md", "docs/RUST.md", "deps/llm-access", "tools/ncmdump-rs", "patches/object_store"]:
        assert not is_cross_cutting(file) and owning_crate(file, dirs) is None
    assert owning_crate("crates/frontend/src/app.rs", dirs) == FRONTEND
    assert owning_crate("video/works/demo/production.html", dirs) == FRONTEND
    assert owning_crate("video/works/demo/cuts.csv", dirs) == FRONTEND
    assert owning_crate("video/works/demo/README.md", dirs) is None
    consumers = dependents_closure({STORAGE}, graph)
    assert {"static-flow-store", "sf-cli", "static-flow-backend"} <= consumers
    assert FRONTEND not in consumers
    assert consumers <= vendored_heavy_crates(dirs, graph)
    assert affected_test_mode({"sf-cli", FRONTEND}, graph) == "all"
    assert affected_test_mode({FRONTEND, "staticflow-pingora-gateway"}, graph) == "subset"
    workspace = tomllib.loads((REPO / ROOT_MANIFEST).read_text())["workspace"]
    engines = [REPO / "deps" / name for name in ("lance", "lancedb")]
    owners = set()
    for member, name in dirs.items():
        manifest = tomllib.loads((REPO / member / ROOT_MANIFEST).read_text())
        for path in member_dependencies(workspace, member, manifest):
            if any(path.is_relative_to(engine) for engine in engines):
                owners.add(name)
    assert owners == {STORAGE}, owners
    cli, lib, other = ("sf-cli", "1", None), ("lib", "1", None), ("lib", "2", None)
    lock = {cli: ("lib 1",), lib: (), other: ()}
    assert _lock_reverse_reachable(lock, {lib}) == {cli, lib}
    assert _lock_reverse_reachable(lock, {other}) == {other}
    print("affected-crate selector self-test passed")


def main():
    cmd = sys.argv[1] if len(sys.argv) > 1 else ""
    if cmd == "self-test":
        self_test()
    elif cmd == "detect":
        detect()
    elif cmd == "run-test":
        sys.exit(run_test())
    elif cmd == "run-clippy":
        sys.exit(run_clippy())
    else:
        sys.exit(f"usage: {sys.argv[0]} {{self-test|detect|run-test|run-clippy}}")


if __name__ == "__main__":
    main()
