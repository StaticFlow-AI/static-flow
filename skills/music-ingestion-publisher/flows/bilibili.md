# Bilibili Flows

Use Bilibili as audio source when Netease Cloud Music returns copyright/VIP
errors. Lyrics are still fetched from Netease via `ncmdump-cli lyric`.

## Preconditions

1. Verify login with `ncmdump-cli bili-me --json >/dev/null`. If necessary, ask the user to run `ncmdump-cli bili-login` interactively.
2. `ffmpeg -version` — required for DASH m4s → mp3/flac conversion

## Flow E — One song

1. Search with `ncmdump-cli bili-search "$title" "$artist" -l 10 --json`.
   Read `.results[]`, verify the artist and version, and select an authorized
   recording. Skip unrelated covers, reaction videos and short clips.
2. Set `bvid` from the selected result. Check for an existing record before
   downloading. Continue only if the row count is zero.
   ```bash
   set -eo pipefail
   [[ "$bvid" =~ ^BV[a-zA-Z0-9]+$ ]] || exit 2
   RUST_LOG=warn,sf_cli=info "$SF_CLI_PATH" db --db-path "$MUSIC_DB_PATH" count-rows songs \
     --where "id='bilibili-$bvid'"
   ```
3. Get the video cover, then download into a fresh work directory.
   ```bash
   work=$(mktemp -d /tmp/staticflow-bili.XXXXXXXX)
   cover=$(ncmdump-cli bili-info "$bvid" --json | jq -er '.pic | sub("^http://"; "https://")')
   [[ "$cover" == https://?* ]] || exit 1
   ncmdump-cli bili-download "$bvid" --format mp3 \
     --output "$work/$bvid.mp3" --json > "$work/audio.json"
   audio=$(jq -er '.path' "$work/audio.json")
   test -s "$audio"
   ```
4. Follow [cross-source lyrics](common.md#lyrics-cross-source) to initialize
   `lyric_args`, even when the NetEase track ID is unknown.
5. Use the selected title and performing artist, then verify the row and
   audio as described in [common.md](common.md#verification-post-write).
   ```bash
   "$SF_CLI_PATH" write-music --db-path "$MUSIC_DB_PATH" \
     --file "$audio" --id "bilibili-$bvid" \
     --title="$title" --artist="$artist" --cover-url "$cover" \
     --source bilibili --source-id "$bvid" "${lyric_args[@]}"
   ```

## Flow F — Batch ingestion

Use this flow for multiple authorized recordings.

1. Prepare `(song_name, artist, netease_track_id)` for each recording.
2. Check each selected BV ID using the exact Flow E filter, regardless of catalog size.
3. Follow Flow E for each new song, including the HTTPS cover when writing.
4. Verify all records and run vector backfill if needed.

Rate limit: 1-2 second delay between downloads to avoid throttling.

## Notes

- 大会员: up to 192K AAC or FLAC. Non-VIP: 128K/192K AAC max.
- Audio pipeline: DASH m4s → ffmpeg → mp3 (320kbps CBR) or flac.
- Cover = video thumbnail (`video_detail.pic`). Always https://.
- Album metadata usually unavailable from Bilibili; use song title or
  leave album field as artist name.
- Multi-part videos: only first part audio is downloaded by default.
