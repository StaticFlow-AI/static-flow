---
name: lancedb-optimize
description: >-
  Optimize (compact + prune) all StaticFlow LanceDB tables across content,
  comments, and music databases to merge fragment files and reclaim storage.
---

# LanceDB Optimize

Compact and prune all LanceDB tables to merge accumulated fragment files,
reduce open file descriptors, and improve query performance.

## When To Use
1. Periodic maintenance (recommended weekly or after heavy write activity).
2. After "Too many open files" (os error 24) errors.
3. After bulk imports, batch embeds, or large cleanup operations.
4. Before backups to minimize storage footprint.

## Database Roots

Use `DB_ROOT="$HOME/static-flow-data"` on macOS and `DB_ROOT=/mnt/wsl/data4tb/static-flow-data` on WSL. Run `audit-storage` without a table argument to inventory all tables, including additional legacy tables.

| DB | Path | Tables |
|----|------|--------|
| Content | `$DB_ROOT/lancedb` | `api_behavior_events`, `article_request_ai_run_chunks`, `article_request_ai_runs`, `article_requests`, `article_views`, `articles`, `images`, `interactive_assets`, `interactive_page_locales`, `interactive_pages`, `llm_gateway_keys`, `llm_gateway_usage_events`, `llm_gateway_runtime_config`, `taxonomies` |
| Comments | `$DB_ROOT/lancedb-comments` | `comment_ai_run_chunks`, `comment_ai_runs`, `comment_audit_logs`, `comment_published`, `comment_tasks` |
| Music | `$DB_ROOT/lancedb-music` | `music_comments`, `music_plays`, `music_wish_ai_run_chunks`, `music_wish_ai_runs`, `music_wishes`, `songs` |

## Preconditions
1. Use the current checkout and the OS-specific Cargo target from `AGENTS.md`.
   On macOS use `$HOME/static-flow-data/cargo-target/static_flow`. Prefer the
   freshly built `$CARGO_TARGET_DIR/release-backend/sf-cli` or `$CARGO_TARGET_DIR/debug/sf-cli`.
   For managed Blob v2, never use binaries built before the storage upgrade.
2. Verify CLI works: `<cli> --help`
   - Build if needed: `scripts/build_host.sh cli --release`
3. If the checkout is newer than the chosen binary, rebuild before use.
4. Do not prefer legacy `./bin/sf-cli` snapshots for storage-format-sensitive writes.
5. Verify DB paths exist.

## Execution Workflow

### Step 1: Pre-check — Count Fragments

For each DB root and each table, inspect fragment counts via Lance metadata
instead of counting files under `data/`:

```bash
<cli> db --db-path <db_path> audit-storage --table <table>
```

Report a summary table of fragment counts. Tables with <= 3 fragments can be
skipped (already compact).

### Step 2: Optimize All Tables

For each table that needs compaction:

```bash
<cli> db --db-path <db_path> optimize <table> --all
```

- `--all`: full optimization (compact fragments + rebuild indexes)
- Add `--prune-now` only when immediate version removal is intended and active
  writers and snapshot readers have drained. It sets `older_than=0` and
  `delete_unverified=true`.
- Current Lance can compact managed Blob v2 objects directly. Never rename or
  delete objects under `_blobs` by hand. A format change uses the
  [offline migration procedure](../../docs/cli-user-guide.zh.md#13-表重建与整库迁移).

Run tables sequentially on the live host. Maintenance locks are per table.

### Step 3: Post-check — Verify

1. Re-check fragment counts with `audit-storage`.
2. Verify row counts match pre-optimization counts:
   ```bash
   <cli> db --db-path <db_path> count-rows <table>
   ```
3. Report before/after comparison.

## Selective Optimization

To optimize only specific DBs or tables:

```bash
# Single table
<cli> db --db-path "$DB_ROOT/lancedb" optimize api_behavior_events --all

# All tables in one DB
for t in <table_list>; do
  <cli> db --db-path <db_path> optimize "$t" --all
done
```

## Safety Notes
- Pruning removes historical versions and may invalidate readers of older snapshots.
- If a step fails, inspect the current version and index coverage before retrying.
  Never use pruning or orphan removal as a repair for a failed compact operation.
