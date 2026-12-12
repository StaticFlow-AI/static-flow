# Common Operations

Shared procedures for all ingestion flows.

## Use the matched writer

Resolve `SF_CLI_PATH` and `MUSIC_DB_PATH` from the worker payload or the
[manual setup](../SKILL.md#preconditions). Only ingest via `write-music` so
the stable-row-ID, managed Blob v2 table keeps its audio and metadata together.
A new table generation may assign new internal row IDs. Look up songs by
their business ID.

`sf-cli db` reports row counts, query results and audio verification through
its INFO logger on stderr. The read commands below set `RUST_LOG` for that
invocation so a quiet worker environment still shows the result. Inspect
stderr as well as the exit status. An empty log cannot establish that a
song is absent or that its audio passed verification.

## Verification (Post-Write)

```bash
RUST_LOG=warn,sf_cli=info "$SF_CLI_PATH" db --db-path "$MUSIC_DB_PATH" \
  query-rows songs \
  --where "id='<song_id>'" \
  --columns id,title,artist,album,album_id,cover_image,format
RUST_LOG=warn,sf_cli=info "$SF_CLI_PATH" db --db-path "$MUSIC_DB_PATH" verify-audio --ids '<song_id>'
```
Checklist:
- `title`, `artist`, `album` populated (not "Unknown")
- `album_id` set for Netease tracks
- `cover_image` is a valid `https://` URL (not http, not empty)
- `format` is `mp3` or `flac`

## Cover Image Update

Use `--cover-url "$cover"` in the same `write-music` command as the
audio, title and source ID. See the complete [NetEase](netease.md) and
[Bilibili](bilibili.md) examples. NetEase track details expose
`.album.pic_url`. Bilibili video details use `.pic` and may require
changing an HTTP scheme to HTTPS before writing.

For an approved metadata correction, verify the song ID and cover URL,
then update only the intended record and repeat the checks above.
```bash
"$SF_CLI_PATH" db --db-path "$MUSIC_DB_PATH" \
  update-rows songs \
  --where "id='<song_id>'" \
  --set "cover_image='<cover_url>'"
```

## Lyrics (Cross-Source)

For a Bilibili or local recording, confirm the matching NetEase ID and
version before attaching timed lyrics. Use an empty array when there is
no matching track. `fetch` already does this work for NetEase audio.

```bash
set -eo pipefail
lyric_args=()
if [[ -n "${netease_track_id:-}" ]]; then
  work_lyrics=$(mktemp -d /tmp/staticflow-lyrics.XXXXXXXX)
  ncmdump-cli lyric "$netease_track_id" -o "$work_lyrics" --json > "$work_lyrics/paths.json"
  lrc=$(jq -r '.lrc // empty' "$work_lyrics/paths.json")
  tlyric=$(jq -r '.tlyric // empty' "$work_lyrics/paths.json")
  if [[ -n "$lrc" ]]; then
    test -s "$lrc"
    lyric_args+=(--lyrics "$lrc")
  fi
  if [[ -n "$tlyric" ]]; then
    test -s "$tlyric"
    lyric_args+=(--lyrics-translation "$tlyric")
  fi
fi
```

Pass `"${lyric_args[@]}"` to `write-music` in the same Bash session.
A successful empty lyrics result does not require placeholder files.

## Vector Embedding Backfill

`write-music` auto-generates vectors at ingest time. Only run manually for
songs imported before vector support:
```bash
"$SF_CLI_PATH" embed-songs --db-path "$MUSIC_DB_PATH"
"$SF_CLI_PATH" db --db-path "$MUSIC_DB_PATH" ensure-indexes --table songs
```

## Error Handling

| Error | Action |
|-------|--------|
| NetEase unavailable or preview only | Use an authorized recording in Flow E and check the exact version for lyrics |
| Bilibili login required | Have the user run `ncmdump-cli bili-login` interactively |
| NetEase login required (exit 3) | Have the user run `ncmdump-cli login`. Verify with `ncmdump-cli status --json >/dev/null` |
| NetEase additional verification (8821) | On macOS, use `ncmdump-cli login --web --refresh` interactively |
| NetEase request restricted (-460) | Stop requests to the affected endpoint. A keyword album search may identify individual candidates |
| Destination already exists | Check the existing output or select a new private directory |
| Network timeout | Retry up to 3 times, 5s delay |
| Duplicate ID | Skip unless user confirms overwrite |
| Cover URL missing | Check `ncmdump-cli info "$id" --json` at `.album.pic_url` or Bilibili `bili-info` at `.pic` before writing |
| Cover URL is http:// | Convert to https:// before writing |
| M4A disguised as MP3 | `file <path>` to detect, ffmpeg to convert |
| ffmpeg not found | Install before Bilibili downloads |

## Output Contract

Report after each ingestion:
- `id`, `title`, `artist`, `album`, `album_id`
- `cover_image` (confirm non-empty, https)
- `format` (mp3/flac), `duration_ms`
- `status`: success or error message
