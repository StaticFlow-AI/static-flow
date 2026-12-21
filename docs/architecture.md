# StaticFlow architecture

The CLI and background workers ingest content through the same stores used by
the Axum API. The Yew frontend calls that API. Media streaming runs separately,
and Pingora directs requests to the active backend. See [storage and operations](operations.md)
for live data and routing.

## Source tree

```text
# Workspace crates under crates/
frontend/                Yew public site, admin and console links
access-contracts/        Serializable types for the Yew and Axum API boundary
gateway-client/          Streaming HTTP relay and path validation
gateway/                 Pingora ingress and blue/green switching
backend/                 Axum routes, handlers, application composition
cli/                     sf-cli command dispatch and application workflows
workers/                 Article, music and comment workers
worker-runtime/          Process deadlines, cancellation, workspaces and output limits
email-notifier/          Email transport
geoip/                   Local address lookup and region cache
runtime/                 Logging, tracing and shutdown
shared/                  Shared domain types and compatibility exports
lance-storage/           Embedded LanceDB, managed blobs and stable row IDs
store/                   Compatibility exports for the domain stores
content-store/           Articles, indexing, links and images
interactive-store/       Interactive pages
music-store/             Music catalogue and audio
video-store/             Video releases, managed editions and chapter search
workflow-store/          Requests, comments, tasks and related state
gateway-archive/         Historical gateway tables and archive maintenance
table-maintenance/       Shared table inspection and optimization
table-admin/             CLI table operations, schema and database maintenance
import/                  Content ingestion and transformations
embedding/               Text and image embeddings
media-service/           Local streaming and processing
media-types/             Media contract types

# Non-crate directories
video/               Reusable production scripts, cut lists and per-film retrospectives
skills/              Agent skill definitions (symlinked by .agents/skills & .claude/skills)
scripts/             Shell/Python scripts — launchers, workers, cloud releases, CI affected-set, e2e tests
docs/                Technical documentation, deep-dives, ops & monitor runbooks
content/             Article Markdown source files and images
conf/                Configuration files (Pingora gateway YAML templates)
deployment-examples/ Active self-hosted & cloud systemd templates (systemd/) + legacy Nginx configs
tools/               Third-party utility submodules (ncmdump-rs, pb-mapper)
bin/                 Exported local binaries (ignored in git)
patches/             Archived object_store patch
deps/                Tracked dependencies and the independent llm-access workspace
                     (live operator console: deps/llm-access/apps/llm-access-frontend)
```

## Embedded storage

`static-flow-lance` in [crates/lance-storage](../crates/lance-storage) is the
only workspace crate with direct Lance, LanceDB and Arrow dependencies.
It owns table creation, stable row IDs, managed Blob v2 reads and writes,
column encoding and metadata updates. Its public re-exports give low-level
queries the same Arrow and Lance types as the storage helpers.

The CLI and backend share compiled storage libraries and domain stores.
`static-flow-table-admin` owns the CLI table commands. The narrow
`static-flow-table-maintenance` library is usable by other callers. The public `static_flow_store::storage` path stays available. The
library has no dependency on app models, embedding, Axum or Yew. WASM builds
stay outside this graph. See [shared host builds](development.md#shared-host-builds).

## Dependencies and integration peers

Initialize the five build dependencies using
`scripts/init_public_build_submodules.sh`. Additional submodules supply
optional services, tools or the independent LLM workspace.

| Submodule | Path | Repository | Role |
|---|---|---|---|
| lance | `deps/lance` | `acking-you/lance` | Public build dep (pinned upstream `main`) |
| lancedb | `deps/lancedb` | `acking-you/lancedb` | Public build dep (pinned upstream `main`) |
| pingora | `deps/pingora` | `acking-you/pingora` | Public build dep (`feat/static-flow`) |
| ffmpeg-sidecar | `deps/ffmpeg-sidecar` | `acking-you/ffmpeg-sidecar` | Public build dep (media transcoding) |
| jieba-rs | `deps/jieba-rs` | `StaticFlow-AI/jieba-rs` | Public build dep (Chinese tokenization) |
| object_store | `patches/object_store` | `acking-you/arrow-rs-object-store` | Archived 0.12 patch, outside the current build graph |
| llm-access | `deps/llm-access` | `acking-you/llm-access` | Managed multi-provider LLM services + React console |
| juicefs | `deps/juicefs` | `acking-you/juicefs` | Optional cloud JuiceFS client build source |
| ncmdump-rs | `tools/ncmdump-rs` | `acking-you/ncmdump-rs` | Optional NCM/music ingestion CLI tool |
| pb-mapper | `tools/pb-mapper` | `acking-you/pb-mapper` | Cloud-to-local TCP tunnel & relay utility |

The root manifest excludes `deps/`. Follow the
[integration order](development.md#llm-access-integration) when changing the
[llm-access workspace](https://github.com/acking-you/llm-access) and its gitlink.

## Operator console

Yew routes under `/admin/llm-gateway` and `/admin/kiro-gateway` hand off to
the React console at `127.0.0.1:19191`. Administration stays on authenticated routes.

| Public page | Action |
| --- | --- |
| `/llm-access` | Copy the gateway base and manage public key requests. |
| `/llm-access/help` | Build a Messages or Responses request and toggle SSE streaming. |
| `/kiro-access` | Copy client settings for the OpenAI SDK or Claude Code. The old quota-status URL opens this view. |
| `/llm-access/usage` | Query one key by time range. Changing the key clears the last result and cancels the request. |

Both `/api/llm-gateway/v1` and `/api/kiro-gateway/v1` accept `/messages`
and stateless `/responses`. The OpenAI SDK needs the `/v1` suffix. Claude
Code appends `/v1/messages` to the gateway root automatically.

In `deps/llm-access/apps/llm-access-frontend/src/console` use
`ConsoleApp.tsx` for navigation, `pages/InventoryPage.tsx` for Kiro,
Cursor, Grok Build and OpenCode inventories, and `key-editor.tsx` and
`fallback-editor.tsx` for key settings and routing. Grok Build belongs to the
Cursor inventory. The review key selector uses `/admin/llm-gateway/review-keys`.
The operator console has separate Rust and frontend checks in the child repository.
