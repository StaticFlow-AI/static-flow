# Storage and operations

Read the [production runbook](ops-runbook.md) before a release and the
[migration procedure](cli-user-guide.zh.md#13-表重建与整库迁移) before rewriting
data. A developer checkout can also be a live host. Check the actual supervisor,
ports and data roots first. On macOS inspect launchd. The tmux inventory below
describes the WSL setup. Never restart the gateway during an ordinary update.

## LanceDB Data Location
On WSL the three data directories are as follows. Use the corresponding Mac paths below on macOS.

- Content DB — `/mnt/wsl/data4tb/static-flow-data/lancedb`
  tables: `articles`, `images`, `taxonomies`, `article_views`, `api_behavior_events`,
  `article_requests`, `article_request_ai_runs`, `article_request_ai_run_chunks`,
  `interactive_pages`, `interactive_page_locales`, `interactive_assets`,
  `llm_gateway_keys`, `llm_gateway_usage_events`, `llm_gateway_runtime_config`
- Comments DB — `/mnt/wsl/data4tb/static-flow-data/lancedb-comments`
  tables: `comment_tasks`, `comment_published`, `comment_audit_logs`,
  `comment_ai_runs`, `comment_ai_run_chunks`
- Music DB — `/mnt/wsl/data4tb/static-flow-data/lancedb-music`
  tables: `songs`, `music_plays`, `music_comments`,
  `music_wishes`, `music_wish_ai_runs`, `music_wish_ai_run_chunks`

On WSL use `/mnt/wsl/data4tb/static-flow-data`. On the Mac the live root is
`$HOME/static-flow-data`. Use its `lancedb`, `lancedb-comments` and `lancedb-music`
entry points for every writer and reader, including CLI operations. They must
resolve to the same generation as the launchd backend. The sibling
`lancedb.world.sqlite3` is independent of the Lance tables.

The local content DB `llm_gateway_*` tables are legacy/source-of-migration
state. Current production LLM access is owned by the cloud `llm-access`
service:
- shared Neon control config under `/mnt/llm-access/config/neon.env`
- retained rollback SQLite snapshot under `/mnt/llm-access/control/llm-access.sqlite3`
- local hot journal under `/var/lib/staticflow/llm-access/usage-journal`
- tiered DuckDB analytics with an active local VM segment under
  `/var/lib/staticflow/llm-access/analytics-active`
- archived immutable DuckDB segments on JuiceFS under
  `/mnt/llm-access-usage/analytics/segments`
- narrow archived-segment catalog in Neon Postgres (`llm_usage_segments`,
  `llm_usage_segment_events`, `llm_usage_segment_key_rollups`), optionally
  fronted by Valkey request-cache keys
- per-event heavy usage detail payloads as compressed pack files under
  `/mnt/llm-access-usage/details/packs/...`

Current storage invariants:
- All current production tables use stable row IDs.
- New tables use the stable Lance file format, v2 manifest paths and stable row IDs.
- Managed Blob v2 tables include content DB `images.data`, `interactive_assets.bytes`;
  music DB `songs.audio_data`.
- `images.thumbnail` remains regular `Binary`; only original payloads use blob v2.

A full upgrade uses `sf-cli db --db-path "$source" rewrite-storage --destination "$new"`
for each database, followed by `--verify-only` and a check for concurrent writes.
Read [the migration procedure](cli-user-guide.zh.md#13-表重建与整库迁移).
Resolve logical `_rowid` and payloads on the same pinned table. New generations
may assign different internal IDs. Keep application IDs as durable references.
Only run maintenance clients that understand managed blobs. Never point an
old backend, CLI, worker or pruning job at a newly written generation.

When invoking `sf-cli`, default `--db-path` should point to the content DB
(`.../lancedb`) unless explicitly overridden.

For backend local startup via `scripts/start_backend_from_tmp.sh`, prefer one root:
- `DB_ROOT=/path/to/data-root` (auto-resolves content/comments/music DBs)
- Optional explicit overrides: `DB_PATH`, `COMMENTS_DB_PATH`, `MUSIC_DB_PATH`

## Runtime Log Paths
Default runtime log root: `./tmp/runtime-logs` (override: `STATICFLOW_LOG_DIR`)

- Backend: `./tmp/runtime-logs/backend/{app,access}/current.*.log`
- Canary: `./tmp/runtime-logs/backend-canary-<port>/{app,access}/current.*.log`
- Gateway: `./tmp/runtime-logs/gateway/{app,access}/current.*.log`
  plus `./tmp/runtime-logs/gateway/daemon-stderr.log`

Logs rotate hourly, retain up to 4 files per stream.

## Local Notes Source (Obsidian)
Primary local notes: `/mnt/e/note-by-obsidian/learning`

## Current Production Deployment Mode
The active cloud front door and single live `core` now run on AWS
Lightsail, while local StaticFlow still serves content, comments, music,
media, frontend, and Pingora blue/green slots.

Traffic path:
- `https://ackingliu.top` / `https://www.ackingliu.top` → AWS Caddy `:443`
  → route split
- `https://staticflow.cc` / `https://www.staticflow.cc` → Cloudflare
  orange-cloud → the same AWS Caddy origin `:443` → route split
- Main Codex/Kiro LLM paths (`/v1/*`, `/cc/v1/*`, `/api/llm-gateway/*`,
  `/api/kiro-gateway/*`, `/api/codex-gateway/*`, `/api/llm-access/*`)
  → cloud `llm-access` `127.0.0.1:19080`
- Codex image generation/edit paths (`/v1/images/{generations,edits}`,
  `/api/{codex,llm}-gateway/[v1/]images/{generations,edits}`)
  → cloud `llm-access-codex-image` `127.0.0.1:19082`
- Cursor/Grok gateway path (`/api/cursor-gateway/v1/*`, stripped to `/v1/*`)
  → cloud `llm-access-cursor` `127.0.0.1:19090`
- Antigravity gateway path (`/api/antigravity-gateway/v1/*`, stripped to `/v1/*`)
  → cloud `llm-access-antigravity` `127.0.0.1:19095`
- Cloud loopback-only services (never exposed on public Caddy):
  - `llm-access-usage-worker` `127.0.0.1:19081` (journal consumer & usage queries)
  - `llm-access-opencode` `127.0.0.1:19085` (OpenCode decision gateway for Kiro Thinking Guard)
  - `llm-access-monitor` `127.0.0.1:19092` (Linux `/proc` + cgroup v2 + PSI + JuiceFS sampler)
  - `llm-access-oauth` `127.0.0.1:19194` (remote OAuth account login & console grant handoff)
- Non-LLM paths → cloud pb-mapper client `127.0.0.1:39080` → configured cloud
  pb-mapper relay from private env
  → local Pingora `127.0.0.1:39180` → active backend slot (`:39080` / `:39081`)
  + local media service (`:39085`)
- Local operator console (`127.0.0.1:19191`) reaches cloud control planes via
  `pbmapper-llm-access-aws` (`:19182`), `pbmapper-llm-access-cursor-aws`
  (`:19183`), and SSH loopback tunnels for monitor (`:19092`), OAuth (`:19194`),
  Antigravity (`:19195`), and OpenCode (`:19196`)

Additional external Dario proxy:
- A separate Azure VM runs Dario at `http://20.115.164.89:3456`.
- Its local source checkout for inspection is `/home/ts_user/llm_pro/dario`.
- Its operational runbook is `docs/dario-azure-proxy-runbook.md`.
- It is not the current AWS `llm-access` production path. Do not route
  StaticFlow production LLM traffic to it unless the task explicitly asks for
  that design change.

Key rules:
- Before any "publish online" / "release to production" action, classify the
  deployment plane first:
  - Cloud `llm-access*` on AWS for LLM/API paths (`/v1/*`, `/cc/v1/*`,
    `/api/llm-gateway/*`, `/api/kiro-gateway/*`, `/api/codex-gateway/*`,
    `/api/llm-access/*`, `/api/cursor-gateway/v1/*`,
    `/api/antigravity-gateway/v1/*`, plus loopback OpenCode/image/worker/OAuth/monitor)
  - Local self-hosted StaticFlow behind Pingora for non-LLM site/backend/media paths
- If the change only touches `llm-access*`, provider gateways, or operator
  console backend contracts, default the production release target to the
  affected AWS `llm-access*` service, not the local `39180` Pingora stack.
- Make llm-access source changes in the standalone `deps/llm-access` repository.
  Run cloud release orchestration from this StaticFlow root, whose scripts use
  `LLM_ACCESS_DIR=deps/llm-access` by default; verify that the parent gitlink and
  intended child commit agree before release.
- Do not build or hot-update the local self-hosted backend as part of a cloud
  `llm-access` release unless the user explicitly asks for the non-LLM/local
  site path too.
- Do not restart the local Pingora gateway (`39180`) during routine hot updates.
- For production frontend builds, **only** use `scripts/build_frontend_selfhosted.sh`
  (compiles `STATICFLOW_API_BASE=/api`). Bare `trunk build --release` falls back
  to `localhost:3000/api` and breaks public users.
- Agents may inherit local proxy env vars; unset them for direct-public checks.
- `/_caddy_health` only proves Caddy is alive, not the full pb-mapper data path.
- Live AWS `llm-access*.service` units run as `ts_user`, not `llm-access`; do
  not change the systemd templates back to a non-existent service user unless
  you also provision that user on the host.
- Cloud `llm-access` services must stay independently deployable. Use the
  targeted release script for the changed binary/unit and never restart an
  unaffected service:
  - `scripts/release_llm_access_cloud_api_only.sh` (`llm-access.service`, `:19080`)
  - `scripts/release_llm_access_cloud_worker_only.sh` (`llm-access-usage-worker.service`, `:19081`)
  - `scripts/release_llm_access_cloud_codex_image_only.sh` (`llm-access-codex-image.service`, `:19082`)
  - `scripts/release_llm_access_cloud_opencode_only.sh` (`llm-access-opencode.service`, `:19085`)
  - `scripts/release_llm_access_cloud_cursor_only.sh` (`llm-access-cursor.service`, `:19090`)
  - `scripts/release_llm_access_cloud_antigravity_only.sh` (`llm-access-antigravity.service` `:19095` & `llm-access-oauth.service` `:19194`)
- The usage worker now depends on the shared control JuiceFS mount, the
  dedicated usage JuiceFS mount, and the shared Neon config file
  `/mnt/llm-access/config/neon.env`. Do not reintroduce
  `LLM_ACCESS_USAGE_DETAILS_OBJECT_STORE_URL` or direct R2 detail uploads;
  packed usage details now live under `/mnt/llm-access-usage/details/...`.
- For cloud `llm-access` memory changes, remember that
  `/etc/systemd/system/llm-access.service.d/resource-guard.conf` can override
  the base unit. Raising the limit in the template alone is not sufficient if a
  later drop-in still pins the old ceiling.
- Keep the llm-access console Overview and Kiro runtime landing pages
  lightweight (`/console`, `/console/kiro/runtime` in
  `apps/llm-access-frontend`). Do not eagerly fetch full
  `accounts`/`keys`/`groups` inventory on first paint when those pages only
  need summary/config/cache preview data. Key inventory belongs on
  `/console/kiro/keys` and `/console/codex/keys`.

For full cloud/AWS/Valkey/JuiceFS/systemd details and emergency recovery, see
`docs/ops-runbook.md` and `docs/llm-access-monitor.md`.

On macOS the persistent backend and Pingora gateway are supervised by launchd.
Check `launchctl list | grep staticflow` and
`lsof -nP -iTCP:39180 -sTCP:LISTEN` before a local cutover. Use a separate
candidate port and the current release-backend artifact. Update both the
active upstream and the first priority backend in the gateway YAML. Reload
the verified gateway listener with SIGHUP and keep it running. Verify the
local and public health responses and media bytes before retiring old tables.
On this host the permanent backend runs from `bin/static-flow-backend`.

WSL tmux-supervised runtime (restored via `scripts/restore_local_tmux_services.sh`;
slot color is runtime state, not a constant — verify `conf/pingora/staticflow-gateway.yaml`,
`39180/api/healthz`, and active tmux sessions before assuming blue vs green):

Legacy GCP rollback sessions may still exist locally. Do not assume they are
the active production path.

| tmux session | Role | Address |
|---|---|---|
| `sf-gateway` | Pingora ingress (do not stop) | `127.0.0.1:39180` |
| `sf-backend-blue` or `sf-backend-green` | Current active/inactive backend slots | `127.0.0.1:39080` / `127.0.0.1:39081` |
| `sf-media` | Local media streaming/transcode service | `127.0.0.1:39085` |
| `gpt2api-rs` | GPT2API image gateway | `127.0.0.1:18787` |
| `pbmapper-sf-backend-aws` | Registers gateway with active AWS cloud relay | configured in private env |
| `pbmapper-llm-access-aws` | Subscribes active AWS cloud `llm-access` locally | `127.0.0.1:19182` |
| `pbmapper-llm-access-cursor-aws` | Subscribes cloud `llm-access-cursor` admin locally (`--full`) | `127.0.0.1:19183` |
| `llm-access-monitor-aws` | SSH tunnel to cloud `llm-access-monitor` (`--full`) | `127.0.0.1:19092` |
| `sf-llm-access-oauth-aws` | SSH tunnel to cloud `llm-access-oauth` (`--full`) | `127.0.0.1:19194` |
| `sf-llm-access-antigravity-aws` | SSH tunnel to cloud `llm-access-antigravity` (`--full`) | `127.0.0.1:19195` |
| `sf-llm-access-opencode-aws` | SSH tunnel to cloud `llm-access-opencode` (`--full`) | `127.0.0.1:19196` |
| `sf-ai-review` | Local AI review backend for operator console (`--full`) | `127.0.0.1:19190` |
| `sf-llm-access-frontend` | llm-access operations console Vite preview (`--full`) | `127.0.0.1:19191` |
| `pbmapper-llm-access-frontend-aws` | Publishes the local console through the AWS relay (`--full`) | `127.0.0.1:19191` |
| `pbmapper-home-ubuntu-aws` | Registers local SSH with active AWS cloud relay | configured in private env |
| `pbmapper-codex-remote-aws` | Registers local Codex remote endpoint with active AWS cloud relay | configured in private env |
| `antigravity-manager` | Optional local Antigravity Manager (`--with-antigravity`) | `127.0.0.1:8045` |
