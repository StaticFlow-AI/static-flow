# NetEase Cloud Music

Use the [matched binaries and database](../SKILL.md#preconditions) in one
Bash session. The CLI reads the local login and handles all NetEase requests.
Keep credentials out of commands, logs and result files. Only ingest content
the user is authorized to use.

## Flow A — One song

### Select a recording

```bash
set -eo pipefail
ncmdump-cli search "$keyword" -t track -l 10 -p 1 --json |
  jq -r '.tracks[] | [.id, .name, (.artists | map(.name) | join(", ")), .album.name, .duration_ms] | @tsv'
```

Match title, artist, version and duration. The search response may omit
artwork. `ncmdump-cli info "$song" --json` includes the album's cover link
when available. A song may be a numeric ID, `netease-<ID>` or a quoted
NetEase song URL. Use the resolved numeric ID below.

### Check the destination before any download

Set `id` to the selected track ID. Check the exact business ID in the
worker's database, including for large catalogs.

```bash
set -eo pipefail
: "${SF_CLI_PATH:?}" "${MUSIC_DB_PATH:?}" "${id:?}"
[[ "$id" =~ ^[1-9][0-9]*$ ]] || exit 2
RUST_LOG=warn,sf_cli=info "$SF_CLI_PATH" db --db-path "$MUSIC_DB_PATH" count-rows songs \
  --where "id='netease-$id'"
```

Continue only after confirming zero matching rows. A failed check must
stop the import. Report an existing match and skip it unless the user has
explicitly requested a metadata update. The writer preserves existing audio.

### Prepare audio, metadata and lyrics together

```bash
set -eo pipefail
work=$(mktemp -d /tmp/staticflow-netease.XXXXXXXX)
manifest="$work/result.json"
ncmdump-cli fetch "$id" -q exhigh -o "$work" --json > "$manifest"
```

`fetch` creates `$work/$id/` once the transfer succeeds. Its JSON contains
`track`, `metadata` (path to `track.json`), `audio`, `format`, `bytes`,
`lyrics` and `translation`. The last two paths may be `null`. If the service
only offers a preview or refuses a download, follow [common.md](common.md).
An authentication or network error is a separate issue. Keep the original
recording selection for any later retry.

### Validate and write

Use the paths in the JSON. The writer accepts MP3 and FLAC. If the service
returned a different format, stop and report the actual format. Never rename
an audio extension to simulate a conversion.

```bash
set -eo pipefail
jq -e --arg id "$id" '
  (.track.id | tostring) == $id and
  (.track.name | length) > 0 and
  (.track.artists | length) > 0 and
  all(.track.artists[]; (.name | length) > 0) and
  (.track.album.name | length) > 0 and .track.album.id > 0 and
  (.track.album.pic_url | test("^https://[^/?#[:space:]]+([/?#]|$)")) and
  (.format == "mp3" or .format == "flac") and .bytes > 0
' "$manifest" >/dev/null
audio=$(jq -er '.audio' "$manifest")
metadata=$(jq -er '.metadata' "$manifest")
test -s "$audio" && test -s "$metadata" || exit 1
test "$(wc -c < "$audio" | tr -d '[:space:]')" = "$(jq -er '.bytes' "$manifest")"
title=$(jq -er '.track.name' "$manifest")
artist=$(jq -er '.track.artists | map(.name) | join(", ")' "$manifest")
album=$(jq -er '.track.album.name' "$manifest")
album_id=$(jq -er '.track.album.id' "$manifest")
cover=$(jq -er '.track.album.pic_url' "$manifest")
lyrics=$(jq -r '.lyrics // empty' "$manifest")
translation=$(jq -r '.translation // empty' "$manifest")
lyric_args=()
if [[ -n "$lyrics" ]]; then
  test -s "$lyrics"
  lyric_args+=(--lyrics "$lyrics")
fi
if [[ -n "$translation" ]]; then
  test -s "$translation"
  lyric_args+=(--lyrics-translation "$translation")
fi

"$SF_CLI_PATH" write-music --db-path "$MUSIC_DB_PATH" \
  --file "$audio" --id "netease-$id" \
  --title="$title" --artist="$artist" --album="$album" --album-id "$album_id" \
  --cover-url "$cover" --source netease --source-id "$id" "${lyric_args[@]}"
```

### Verify the record and audio

```bash
RUST_LOG=warn,sf_cli=info "$SF_CLI_PATH" db --db-path "$MUSIC_DB_PATH" query-rows songs \
  --where "id='netease-$id'" \
  --columns id,title,artist,album,album_id,cover_image,format,duration_ms,source,source_id
RUST_LOG=warn,sf_cli=info "$SF_CLI_PATH" db --db-path "$MUSIC_DB_PATH" verify-audio --ids "netease-$id"
```

Compare the row with the manifest, confirm the audio check passed and
follow the [output contract](common.md#output-contract). Report the stable
business ID `netease-<ID>` in the worker result.

## Flow D — Artist or album

```bash
set -eo pipefail
ncmdump-cli search "$artist_name" -t artist -l 10 --json
ncmdump-cli artist "$artist_id" -p 1 -l 20 --json
```

Check `.artist.id` and `.albums`. Request another page when `.more` is true.
If the service restricts the catalog with `-460`, stop paging. Use
`ncmdump-cli search "$artist_name" -t album --json` for individual album
candidates. A keyword search may include other artists or compilations and
cannot establish that a discography is complete.

```bash
ncmdump-cli album "$album_id" --json |
  jq '{album, artists, tracks: [.tracks[] | {id, name, artists, duration_ms}]}'
```

Verify artist IDs and the requested edition, then follow Flow A for each
selected track. Check each ID individually and keep per-song results.
For a playlist, compare `.tracks | length` with `.track_count` before
reporting completeness. Report missing or unavailable recordings explicitly.
