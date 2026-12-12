# Local file flows

Use the [matched writer and database](../SKILL.md#preconditions). Keep the
source and any existing output. Check the intended song ID before writing
and skip existing records unless the user approved a metadata update.

## Flow B — Convert NCM

Set `input` to the original file. Read the converter's actual output path
so spaces, non-ASCII names and the original audio format are preserved.

```bash
set -eo pipefail
work=$(mktemp -d /tmp/staticflow-ncm.XXXXXXXX)
ncmdump-cli dump --output "$work" --json -- "$input" > "$work/files.json"
audio=$(jq -er 'select(length == 1) | .[0].path' "$work/files.json")
test -s "$audio"
```

For a folder use `ncmdump-cli dump -d "$directory" -r -o "$work" --json`.
The JSON array maps each `input` to its output `path`. Check the exit code
and review individual failures before processing a partial batch.
Never pass `--remove`. Use Flow C for each confirmed output and keep
`--source ncm_local` for converted files.

## Flow C — Import MP3 or FLAC

Set `audio` to the selected file and `source` to `ncm_local` or `manual`.
The default business ID is the source followed by a hyphen and the file
stem. Inspect that ID in the songs table before writing.

```bash
"$SF_CLI_PATH" write-music --db-path "$MUSIC_DB_PATH" \
  --file "$audio" --source "$source"
```

The writer detects title, artist, album and duration from the audio tags.
Pass explicit `--title`, `--artist`, `--album` and `--album-id` when needed.
Use [cross-source lyrics](common.md#lyrics-cross-source) if the matching
NetEase ID is known and include the resulting `lyric_args` in the same write.
Attach available cover art and [verify the row and audio](common.md#verification-post-write).
