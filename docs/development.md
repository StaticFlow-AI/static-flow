# Development, CI and Git

Start at the repository root. Install Git, Rustup, Python 3.11+, protoc and
the native build tools. Initialize only the public build dependencies with
`scripts/init_public_build_submodules.sh`. [rust-toolchain.toml](../rust-toolchain.toml)
pins the stable compiler, Cargo, Clippy and the WASM target.

## Local builds

The live backend shares this host. Run **one local Rust build or check at a
time**, including Trunk, every child workspace and every dependency checkout.
Before each build, run `pgrep -af 'cargo|rustc|trunk|ld|lld|mold'`. On macOS
also inspect `ps -axo pid,comm` to distinguish compilers from unrelated
processes. Wait for active builds. Use 4–8 jobs, fewer only under memory pressure.

| Host | Required disk check | StaticFlow `CARGO_TARGET_DIR` |
| --- | --- | --- |
| macOS | `df -h "$HOME/static-flow-data"` | `$HOME/static-flow-data/cargo-target/static_flow` |
| WSL | `df -h /mnt/wsl/data4tb` | `/mnt/wsl/data4tb/static-flow-data/cargo-target/static_flow` |

Keep at least **30 GB free** on the shared Mac, including during each build.
Budget for the expected peak, monitor long jobs and pause growing workloads
with headroom. Preserve shared dependency caches and live binaries. Use a
hosted CI runner for a cold build that cannot fit the local budget.

Verify the WSL mount or Mac directory before use. Keep artifacts outside the
checkout on those hosts. Clear inherited project overrides before switching
workspaces. Each child uses its own sibling directory, including `llm-access`
and `ncmdump-rs`. To select StaticFlow's defaults in a fresh shell, run

```bash
ROOT_DIR="$PWD"
source scripts/lib_staticflow_paths.sh
printf '%s\n' "$CARGO_TARGET_DIR"
```

## Shared host builds

After the resource checks above, use the [host builder](../scripts/build_host.sh).
It runs the pinned Cargo with `--locked` and four jobs by default. Set
`CARGO_BUILD_JOBS` to change the job count. The Mac guard stops its own build
below 34 GiB of free space to leave room for linking and other writers.

| Command | Output under `$CARGO_TARGET_DIR` |
| --- | --- |
| `scripts/build_host.sh libs` | Prebuild the storage and CLI libraries without linking a binary |
| `scripts/build_host.sh cli` | `debug/sf-cli` |
| `scripts/build_host.sh backend` | `debug/static-flow-backend` |
| `scripts/build_host.sh both --release` | Both binaries in `release-backend/` |

Prewarming is optional. Append `--release` to any mode for the same optimized
host profile. The Makefile export targets use it too. Rebuild a current CLI
before storage writes. Avoid stale `bin/sf-cli` snapshots. Follow the
[storage invariants](operations.md) and verify records after publishing.

Cargo [unifies features](https://doc.rust-lang.org/cargo/reference/features.html#feature-unification)
across the selected packages. Each command selects `static-flow-lance`,
`sf-cli` and `static-flow-backend`, then limits the output with `--lib` or
`--bin`. Separate `cargo build -p` calls can resolve different dependency
features. Keep the same target directory, toolchain, target, profile and
flags. Tests, Clippy and release builds can need their own artifacts.
Changing engine source or enabled features also requires recompilation.
The storage crate requests the same Zstd defaults as Pingora. This keeps
Arrow IPC compression features stable when moving between a host build
and a workspace build. Removing that dependency changes the storage graph.
The library and its dependencies are cached by Cargo as a set of Rust
libraries. Keep the build directory intact. Development builds retain
incremental compilation for workspace code. External packages, including
vendored path dependencies, reuse their compiled libraries without saving
per-function incremental state. Avoid `make clean` between edits. If a
single binary needs a clean rebuild, limit `cargo clean -p` to its package.

Run `python3 -B scripts/check_host_reuse.py` to build CLI, backend and CLI
in sequence. The check requires identical artifact paths and
[`fresh` Cargo events](https://doc.rust-lang.org/cargo/reference/external-tools.html#artifact-messages)
for the storage library, Lance, LanceDB, Arrow and DataFusion after each
switch. Append `--release` to check the optimized profile separately.

## Exact formatting

Follow [the Rust standard](RUST.md). During local and CI formatting, exclude
all dependency trees. Before running rustfmt, enumerate each new and edited
Rust file, then check both upstream working trees.

```bash
git status --short
git -C deps/lance status --short
git -C deps/lancedb status --short
```

Stop on a dirty dependency until the edits are understood. Never run `cargo fmt`
or another broad formatter here or in either dependency. If a formatter touches
an upstream file, stop and undo only your own collateral edits before continuing.

The [rustfmt pin](../rustfmt-toolchain) keeps unstable import grouping, comment
wrapping and changed-line checks separate from the stable compiler. Supply
each verified path explicitly and repeat the command with `--check`.

```bash
channel="$(cat rustfmt-toolchain)"
rustup toolchain install "$channel" --profile minimal --component rustfmt
rustup run "$channel" rustfmt --edition 2021 --config skip_children=true path/to/changed_file.rs
```

Limit work in legacy files to edited ranges with `--unstable-features --file-lines`.
CI applies the same selection using `scripts/ci_changes.py`.

## Verification

Use `-p <package>` for affected packages and include callers in tests. For
shared changes run the full plan, one command at a time. The Makefile uses
the pinned Cargo, four jobs by default and the Mac free-space guard.

```bash
python3 -B scripts/ci_affected.py self-test
python3 -B scripts/test_host_build.py
make lint
make test
```

For CLI flows, run `./scripts/test_cli_e2e.sh` against temporary data. For the
site see [the local guide](usage.md). Public frontend builds must use
`scripts/build_frontend_selfhosted.sh` to set `STATICFLOW_API_BASE=/api`.
The operator console has separate checks in `deps/llm-access/AGENTS.md`.

[CI](../.github/workflows/ci.yml) tests the selector, fetches the comparison
commit only if needed and checks edited first-party Rust lines. Clippy covers
the changed packages. Tests add reverse dependencies. Shared inputs and
unavailable history trigger full coverage. Direct dependencies compile as
needed. Other repositories keep their own lint and test policies. A pure
documentation or optional gitlink update skips compilation. Superseded PR
runs are cancelled and only the default branch saves caches.

The hosted test job uses [sccache](https://github.com/mozilla/sccache/blob/v0.21.0/docs/GHA.md)
for the Lance and LanceDB source checkouts and `static-flow-lance`. This
avoids recompiling unchanged sources solely because a fresh checkout
changed their timestamps. The [compiler wrapper](../scripts/ci_lance_cache.sh)
passes other crates directly to rustc. Clippy and local builds need no
sccache installation. The action reports cache hits in the job summary.

Inspect a committed range with
`BASE_SHA=HEAD^ HEAD_SHA=HEAD python3 -B scripts/ci_affected.py detect`.
For command previews, set `CI_AFFECTED_DRY_RUN=1`, `MODE=all` and invoke
`python3 -B scripts/ci_affected.py run-clippy` or `run-test`.

## Publication

Review the exact local diff and run the applicable gates before publication.
Check GitHub access only when needed. Commit completed work directly on `main`
or squash a completed branch into local `main` unless asked to keep it separate.

A child repository has its own instructions, branch, lockfile and commit.
Publish it first when authorized. For PRs, require review, green CI and merge
into the child's default branch before any parent PR, including a draft.
Fetch that branch and verify the exact commit with
`git -C <child> merge-base --is-ancestor <commit> origin/main` for a `main`
default. Confirm the staged gitlink matches it. Never publish a reference
available only on a feature branch.

**CI only.** A regular push to `main` also triggers the production frontend
workflow. When authorized only for a main push and CI, include `[skip ci]` in
the commit message and dispatch `ci.yml` explicitly on the verified main tip.
Pass the previous main SHA as `base_sha` for change selection. An empty input
requests a full run. Verify the workflow name, SHA and results. Never dispatch
`deploy.yml` without separate release authorization.

## llm-access integration

The [llm-access repository](https://github.com/acking-you/llm-access) is public.
Initialize it separately with `git submodule update --init deps/llm-access`
when editing the Rust providers or React console. Read its `AGENTS.md`.
Verify both sides of the HTTP contract. Run its Rust and console checks,
then publish the authorized child commit to `main`. Confirm that the remote
tip matches and Linux CI passes at that SHA. Only then update the parent
gitlink and follow the CI-only procedure above when requested.
