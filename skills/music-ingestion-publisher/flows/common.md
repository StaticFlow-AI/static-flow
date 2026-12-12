# Common Operations

Shared procedures for all ingestion flows.

## Use the matched writer

Resolve `SF_CLI_PATH` and `MUSIC_DB_PATH` from the worker payload or the
[manual setup](../SKILL.md#preconditions). Only ingest via `write-music` so
the stable-row-ID, managed Blob v2 table keeps its audio and metadata together.
A new table generation may assign new internal row IDs. Look up songs by
their business ID.

## Verification (Post-Write)

```bash
"$SF_CLI_PATH" db --db-path "$MUSIC_DB_PATH" \
  query-rows songs \
  --where "id='<song_id>'" \
  --columns id,title,artist,album,album_id,cover_image,format
"$SF_CLI_PATH" db --db-path "$MUSIC_DB_PATH" verify-audio --ids '<song_id>'
```
Checklist:
- `title`, `artist`, `album` populated (not "Unknown")
- `album_id` set for Netease tracks
- `cover_image` is a valid `https://` URL (not http, not empty)
- `format` is `mp3` or `flac`

## Cover Image Update

**Recommended**: use `--cover-url` during ingestion (one-step):
```bash
"$SF_CLI_PATH" write-music \
  --db-path "$MUSIC_DB_PATH" \
  --file /tmp/music/<file>.mp3 \
  --cover-url "https://..." \
  ... # other flags
```

**Fallback** (post-write update, if cover URL was not available at ingest time):
```bash
"$SF_CLI_PATH" db --db-path "$MUSIC_DB_PATH" \
  update-rows songs \
  --where "id='<song_id>'" \
  --set "cover_image='<cover_url>'"
```
- Bilibili covers: API returns `http://` — **always convert to `https://`**
  (Bilibili CDN supports https; http causes mixed-content blocking).
- Netease covers: already `https://`.
- Accepts full URL or filename (frontend constructs `/api/images/<filename>`).

## Lyrics (Cross-Source)

Bilibili has no lyrics API. For Bilibili-sourced songs, fetch lyrics from
Netease if the original `netease_track_id` is known:
```bash
ncmdump-cli lyric <netease_track_id>
```
Split output at `--- Translation ---` into `.lrc` and `.tlyric.lrc` files.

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
| Netease 403/VIP/copyright | Switch to Bilibili Flow E; keep Netease for lyrics |
| Bilibili cookie expired | `ncmdump-cli bili-login` (QR, lasts ~6 months) |
| Netease cookie expired | `ncmdump-cli login <MUSIC_U>` |
| Network timeout | Retry up to 3 times, 5s delay |
| Duplicate ID | Skip unless user confirms overwrite |
| Cover URL missing | Fetch from source API. Never leave empty |
| Cover URL is http:// | Convert to https:// before writing |
| M4A disguised as MP3 | `file <path>` to detect, ffmpeg to convert |
| ffmpeg not found | Install before Bilibili downloads |

## Output Contract

Report after each ingestion:
- `id`, `title`, `artist`, `album`, `album_id`
- `cover_image` (confirm non-empty, https)
- `format` (mp3/flac), `duration_ms`
- `status`: success or error message
