# StaticFlow repository guidelines

Read [the Rust standard](docs/RUST.md) before editing Rust. Follow
[development and integration](docs/development.md) for every build, commit
and publication. Keep updates focused on findings and decisions.

## Ownership

- StaticFlow owns the public site, Axum services, Yew UI, CLI, workers,
  mirrored HTTP contracts and release integration. See the
  [crate and dependency map](docs/architecture.md).
- The independent `deps/llm-access` repository owns providers and the live
  `apps/llm-access-frontend` console. Yew gateway-admin routes hand off to it.
  Read its own `AGENTS.md` and use `git -C deps/llm-access`. Keep provider
  implementations in that workspace. Change and verify both sides of a
  shared contract together.
- Follow [worker and publishing rules](docs/agent-workflows.md) for skills,
  author defaults and Xiaohongshu copy, images and comments. Keep worker
  scratch data under the system temporary directory.

## Invariants

- Give new subsystems focused crates. Prefer explicit errors and migrations
  over hidden fallbacks or heuristics. Bound inputs and preserve cancellation.
- Read [storage and operations](docs/operations.md) before data or runtime work.
  Rebuild `sf-cli` when the checkout is newer. Use the content DB by default,
  verify published records and keep all readers on the same data generation.
  Preserve stable row IDs, managed Blob v2 payloads and binary thumbnails.
- Classify local site and cloud LLM work before any release. Production needs
  explicit authorization. Keep Pingora running on `39180`, leave unaffected
  services alone and build public assets only with
  `scripts/build_frontend_selfhosted.sh`. Follow the [runbook](docs/ops-runbook.md).

## Core tests

Extend existing scenarios for publishing and read-back, search, media integrity,
migration and stable IDs, HTTP contracts, worker isolation, routing and safe
cutover. Use temporary databases and fake peers. Avoid live data in tests.

## Verification and Git

- Check disk and compilers before each build. Serialize builds and checks
  across repositories. Use 4–8 jobs when memory allows. Budget for peak
  usage and keep at least **30 GB free** on this Mac throughout.
- On the Mac use [huacnlee/cargo](https://github.com/huacnlee/cargo) on PATH
  with each workspace’s pinned rustc. Leave target directories unset and
  preserve the shared caches. Use `scripts/build_host.sh cli`, `backend` or
  `both` to reuse LanceDB. Keep ThinLTO and serial release links on the Mac
  to limit swap. For other local builds use `scripts/local_build.sh`
  from the intended workspace as described in [development](docs/development.md#local-builds).
- Enumerate changed files and check Lance and LanceDB status before formatting.
  Stop on unexpected edits. Run pinned rustfmt on exact changed Rust files
  only with child traversal off. Never use `cargo fmt`, workspace-wide
  formatting or format a dependency.
- Test affected crates and callers. Run locked first-party Clippy with
  `--no-deps -- -D warnings`, including the WASM target for frontend work.
  Do not lint, test or edit unrelated submodules.
- Review and commit verified work on `main`. Squash completed branches into
  local `main` unless instructed otherwise. Publication and deployment need
  separate authorization. A normal push to `main` can deploy the frontend.
  Follow the [CI-only procedure](docs/development.md#publication) when requested.
- Publish and verify child repositories before changing parent gitlinks.
  Require green Linux CI at the exact `llm-access` commit before recording it.
  See [integration order](docs/development.md#llm-access-integration).
