# StaticFlow architecture

The CLI and background workers ingest content through the same stores used by
the Axum API. The Yew frontend calls that API. Media streaming runs separately,
and Pingora directs requests to the active backend. See [storage and operations](operations.md)
for live data and routing.

## Source tree

```text
# Public workspace crates (12) — all under crates/
crates/frontend/                  Yew/WASM public site + site admin. LLM/Kiro/Codex
                                  `/admin/{llm,kiro}-gateway*` routes are handoff
                                  pages unless STATICFLOW_ENABLE_LEGACY_LLM_ADMIN=1
crates/shared/                    Shared domain types and compatibility facade
crates/lance-storage/             Shared embedded engine, Blob v2, row IDs and text encodings
crates/store/                     LanceDB-backed content, comments, and music stores
crates/embedding/                 Text and image embedding services
crates/backend/                   Axum HTTP server — handlers, routes, state, workers, email
crates/cli/                       sf-cli binary — LanceDB write/query/embed/optimize workflows
crates/media-service/             Local media streaming/processing service (sf-media :39085)
crates/media-types/               Shared media type definitions
crates/email-notifier/            Email notification utilities (package static-flow-email)
crates/gateway/                   Pingora local ingress gateway (blue/green upstream switching)
crates/runtime/                   Shared runtime utilities (logging, tracing, signal handling)

# Non-crate directories
skills/              Agent skill definitions (symlinked by .agents/skills & .claude/skills)
scripts/             Shell/Python scripts — launchers, workers, cloud releases, CI affected-set, e2e tests
docs/                Technical documentation, deep-dives, ops & monitor runbooks
content/             Article Markdown source files and images
conf/                Configuration files (Pingora gateway YAML templates)
deployment-examples/ Active self-hosted & cloud systemd templates (systemd/) + legacy Nginx configs
tools/               Third-party utility submodules (ncmdump-rs, pb-mapper)
bin/                 Exported local binaries (ignored in git)
patches/             Archived object_store patch
deps/                Public dependency submodules + private llm-access workspace
                     (live operator console: deps/llm-access/apps/llm-access-frontend)
```

## Embedded storage

`static-flow-lance` in [crates/lance-storage](../crates/lance-storage) is the
only workspace crate with direct Lance, LanceDB and Arrow dependencies.
It owns table creation, stable row IDs, managed Blob v2 reads and writes,
column encoding and metadata updates. Its public re-exports give low-level
queries the same Arrow and Lance types as the storage helpers.

`sf-cli` uses the library directly for maintenance and goes through
`static-flow-store` for domain operations. The Axum backend uses those same
stores. The public `static_flow_store::storage` path stays available. The
library has no dependency on app models, embedding, Axum or Yew. WASM builds
stay outside this graph. See [shared host builds](development.md#shared-host-builds).

## Dependencies and integration peers

StaticFlow tracks 11 Git submodules across `deps/`, `tools/`, and `patches/`.
Five public build submodules are required to compile the workspace
(`scripts/init_public_build_submodules.sh`), while the remaining six are
an archived patch, optional runtime services, utilities, or the private `llm-access` workspace
(which is a release input and integration peer, not a StaticFlow Cargo
dependency).

| Submodule | Path | Repository | Role |
|---|---|---|---|
| lance | `deps/lance` | `acking-you/lance` | Public build dep (pinned upstream `main`) |
| lancedb | `deps/lancedb` | `acking-you/lancedb` | Public build dep (pinned upstream `main`) |
| pingora | `deps/pingora` | `acking-you/pingora` | Public build dep (`feat/static-flow`) |
| ffmpeg-sidecar | `deps/ffmpeg-sidecar` | `acking-you/ffmpeg-sidecar` | Public build dep (media transcoding) |
| jieba-rs | `deps/jieba-rs` | `StaticFlow-AI/jieba-rs` | Public build dep (Chinese tokenization) |
| object_store | `patches/object_store` | `acking-you/arrow-rs-object-store` | Archived 0.12 patch, outside the current build graph |
| llm-access | `deps/llm-access` | private `acking-you/llm-access` | Managed multi-provider LLM services + React console |
| juicefs | `deps/juicefs` | `acking-you/juicefs` | Optional cloud JuiceFS client build source |
| AntigravityManager | `deps/AntigravityManager` | `acking-you/AntigravityManager` | Optional local Antigravity OAuth/proxy manager (`:8045`) |
| ncmdump-rs | `tools/ncmdump-rs` | `acking-you/ncmdump-rs` | Optional NCM/music ingestion CLI tool |
| pb-mapper | `tools/pb-mapper` | `acking-you/pb-mapper` | Cloud-to-local TCP tunnel & relay utility |

The public workspace uses local paths for its build dependencies. Run
`scripts/init_public_build_submodules.sh` after cloning. The root manifest
excludes `deps`. The private workspace is an integration peer. Authorized
maintainers can initialize it with `git submodule update --init deps/llm-access`.
Follow [the integration order](development.md#publication) before updating a gitlink.

## Operator console

The live operator console for Codex, Kiro, Cursor/Grok, Antigravity, and
OpenCode keys, accounts, groups, fallback routing graphs, usage, host/process
telemetry, moderation, model pricing, runtime config, and proxies is the React
app in `deps/llm-access/apps/llm-access-frontend` (local `127.0.0.1:19191`,
tmux `sf-llm-access-frontend`). Follow `deps/llm-access/AGENTS.md` for that
work.

Default StaticFlow Yew `/admin/llm-gateway*` and `/admin/kiro-gateway*` routes
are handoff pages into that console. The old Yew admin
(`crates/frontend/src/pages/admin_llm_gateway*.rs`,
`admin_kiro_gateway*.rs`) is mounted only when the parent frontend is built
with `STATICFLOW_ENABLE_LEGACY_LLM_ADMIN=1`.

When the task is creating or editing a provider key, account, fallback route,
or any other llm-access control-plane form:

- Edit `deps/llm-access/apps/llm-access-frontend`:
  - Provider inventories (`/console/{codex,kiro,cursor,antigravity,opencode}/*`):
    `src/console/pages/InventoryPage.tsx`
  - Create dialogs: `TypedActionDialog` / `TypedValueFields` in
    `src/console/components.tsx`
  - Existing-key & fallback-graph edits: `src/console/key-editor.tsx`,
    `src/console/fallback-editor.tsx`, `src/console/fallback-canvas.tsx`
  - Account edits: `src/console/account-editor.tsx`
  - Host resources, runtime settings, model pricing, proxies:
    `src/console/pages/{SystemResourcesPage,SettingsPage,PricingPage,ProxiesPage}.tsx`
- Do not treat the Yew pages as the live UI. A `/admin/kiro-gateway/keys` or
  `/admin/llm-gateway/keys` URL in the browser is a handoff, not the form that
  submits the JSON body.
