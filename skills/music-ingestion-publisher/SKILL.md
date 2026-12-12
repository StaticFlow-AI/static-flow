---
name: music-ingestion-publisher
description: >-
  Ingest music into StaticFlow Music DB via ncmdump-rs CLI and sf-cli:
  search/download from Netease Cloud Music or Bilibili, decrypt local NCM
  files, extract metadata/lyrics/cover art, and publish to lancedb-music.
---

# Music Ingestion Publisher

Ingest music files into the StaticFlow Music LanceDB from multiple sources.

## Source Selection Strategy

1. **Netease Cloud Music** (preferred) — best metadata, album info, lyrics, cover art.
2. **Bilibili** (fallback) — when Netease returns "VIP-only" or "no copyright" errors.
   Audio from Bilibili, lyrics still fetched from Netease via `track_id`.
3. **Local files** — for NCM decryption or direct mp3/flac import.

When a Netease download fails with 403/VIP/copyright error, automatically
switch to Bilibili: search `"<song_title> <artist>"`, download audio, but
still use `ncmdump-cli lyric <netease_track_id> -o <dir> --json` for lyrics.

## Flow Routing

| Task | Flow | File |
|------|------|------|
| Netease online search/download | A | [flows/netease.md](flows/netease.md) |
| Netease bulk album ingestion | D | [flows/netease.md](flows/netease.md) |
| Bilibili single search/download | E | [flows/bilibili.md](flows/bilibili.md) |
| Bilibili batch ingestion | F | [flows/bilibili.md](flows/bilibili.md) |
| Local NCM decrypt + ingest | B | [flows/local.md](flows/local.md) |
| Local mp3/flac direct ingest | C | [flows/local.md](flows/local.md) |
| Verification / cover / vectors / errors | — | [flows/common.md](flows/common.md) |

## Preconditions

1. **ncmdump-cli**. Use the version pinned in `tools/ncmdump-rs`.
   The examples below use Bash and `jq`. For a worker running without the
   interactive shell's PATH, resolve the executable at the repository root.
   ```bash
   if [[ "$(uname -s)" == Darwin ]]; then
     ncm_target="$HOME/static-flow-data/cargo-target/ncmdump-rs"
   else
     ncm_target="/mnt/wsl/data4tb/static-flow-data/cargo-target/ncmdump-rs"
   fi
   if [[ -x "$ncm_target/release/ncmdump-cli" ]]; then
     export PATH="$ncm_target/release:$PATH"
   elif [[ -x "$PWD/tools/ncmdump-rs/target/release/ncmdump-cli" ]]; then
     export PATH="$PWD/tools/ncmdump-rs/target/release:$PATH"
   fi
   command -v ncmdump-cli
   ncmdump-cli fetch --help
   ```
   If the command is missing or stale, rebuild the submodule in a separate
   target directory after the disk and process checks in `AGENTS.md`.
   Run the following from the repository root, then repeat the CLI checks.
   ```bash
   (cd tools/ncmdump-rs && CARGO_TARGET_DIR="$ncm_target" cargo build --locked -p ncmdump-cli --release --jobs 4)
   ```
2. **sf-cli**. Workers must set `SF_CLI_PATH` and `MUSIC_DB_PATH` from the
   exact `sf_cli_path` and `music_db_path` in their payload. Manual runs use
   the current checkout and the build and disk checks in `AGENTS.md`. Run
   these commands at the repository root before the flow examples.
   ```bash
   ROOT_DIR="$PWD"
   source scripts/lib_staticflow_paths.sh
   cargo build --locked -p sf-cli --release --jobs 4
   export SF_CLI_PATH="$CARGO_TARGET_DIR/release/sf-cli"
   export MUSIC_DB_PATH="${MUSIC_DB_PATH:-$DB_ROOT/lancedb-music}"
   ```
3. **Music DB**. Verify the selected path before writing. The Mac uses
   `$HOME/static-flow-data/lancedb-music` and WSL uses
   `/mnt/wsl/data4tb/static-flow-data/lancedb-music`.
4. **NetEase**. Check the account with `ncmdump-cli status --json >/dev/null`.
   A worker must never open a login window, emit a QR code, log account
   details or read session files. If authorization is required, report
   that the user can run `ncmdump-cli login` interactively on the same host.
5. **Bilibili**. Check `ncmdump-cli bili-me --json >/dev/null` and `ffmpeg -version`
   when using Bilibili.

### CLI reference

Put `--json` before or after a data command. Read stdout as JSON and check
the exit code before using the result. Errors and progress go to stderr.
Exit 1 means a service, file or execution error, 2 means an argument error
and 3 means login or verification is required. See [common.md](flows/common.md).

```text
# NetEase
status / me        Check the saved account without starting a login
login / logout     Interactive account management only
search <terms>     Find tracks, albums, artists or playlists (-t, -l, -p)
info <song>        Track, artists, album, cover link and duration
fetch <song>       Save audio, track.json and available lyrics (-o DIR, -q)
lyric <song>       Use -o DIR to save separate original and translated files
download <song>    Save audio alone (-q, -o)
artist <id>        Page through the artist's albums
album <id>         Album metadata and ordered tracks
playlist <id>      Playlist metadata and available tracks

# Bilibili
bili-search <kw>     Search videos (--limit, --page)
bili-info <bvid>     Video details (title, cover, duration, cid)
bili-download <bvid> Download audio (--format mp3/flac, --output)
bili-login            QR code login (--check to verify)
bili-logout           Clear Bilibili session
bili-me               Current Bilibili user

# NCM
dump <files>     Convert NCM to MP3/FLAC (-d, -r, -o), retaining the source
```

## Hard Rules

- Never delete source audio files.
- Never overwrite existing records unless user confirms.
- **Use the current sf-cli writer**. The songs table uses stable row IDs and
  managed Blob v2 for `audio_data`. Use `write-music` for ingestion. Existing
  IDs retain their original audio during metadata updates.
- **Binary location**:
  - Worker runs: payload field `sf_cli_path` is the source of truth.
  - Manual runs use the release binary built above.
  - Do not replace that with legacy `./bin/sf-cli` or stale `target/*/sf-cli` snapshots for blob v2 tables.
- **Cover image is MANDATORY** for online tracks. Must be `https://` URL.
  Use `--cover-url` to set it during ingestion (preferred over post-write update).
- **Album metadata is MANDATORY** when available (Netease tracks).
- **Lyrics**. `fetch` requests lyrics automatically. For other sources
  with a known NetEase track ID, use the [cross-source procedure](flows/common.md#lyrics-cross-source).
  Only pass paths that were actually returned.
- All songs must have `searchable_text` populated (auto by sf-cli).
- Verify record after write (see `common.md`).
- Bilibili downloads require ffmpeg in PATH.
- Bilibili cover URLs must use `https://` (not `http://`).
