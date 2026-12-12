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

Use a freshly built `$CARGO_TARGET_DIR/{release,debug}/sf-cli` for storage
work. Rebuild when the checkout is newer. Never use a stale `bin/sf-cli`
snapshot for writes. Follow [storage invariants](operations.md) and verify
records after publishing.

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
shared changes run the full plan, one command at a time.

```bash
python3 -B scripts/ci_affected.py self-test
cargo clippy --locked --no-deps --workspace --exclude static-flow-frontend --all-targets --jobs 4 -- -D warnings
cargo clippy --locked --no-deps -p static-flow-frontend --target wasm32-unknown-unknown --jobs 4 -- -D warnings
cargo test --locked --workspace --jobs 4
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

## Private workspace

Until the owner confirms private Actions capacity is restored, follow
`deps/llm-access/AGENTS.md`. Review correctness, security, HTTP contracts,
failure behavior and tests locally. Resolve findings, run all local gates,
fetch the default branch and check for divergence. Use direct `main` with
hosted CI skipped only when publication is authorized. Verify the remote tip
before recording the child commit here. A parent status alone cannot establish
the state of a child checkout.
