#!/usr/bin/env python3
"""Export chapters and dialogue from a film.json or prepared manifest."""

import argparse
import json
from pathlib import Path
import re
import tempfile


def srt_time(ms):
    secs, ms = divmod(ms, 1000)
    mins, secs = divmod(secs, 60)
    hours, mins = divmod(mins, 60)
    return f"{hours:02d}:{mins:02d}:{secs:02d},{ms:03d}"


def export(data, duration, out):
    chapters = data["chapters"]
    if not chapters or chapters[0]["start_ms"] != 0 or not duration:
        raise ValueError("expected a timeline starting at 0 and a positive duration")
    if out.exists():
        raise ValueError("choose a fresh output directory")
    markers = [";FFMETADATA1"]
    cues = []
    for chapter, end in zip(chapters, [s["start_ms"] for s in chapters[1:]] + [duration]):
        start = chapter["start_ms"]
        if not 0 <= start < end <= duration:
            raise ValueError("invalid chapter order")
        title = re.sub(r"([\\;#=])", r"\\\1", chapter["title"].strip())
        if not title or len(title.splitlines()) != 1:
            raise ValueError("invalid chapter name")
        markers += ["[CHAPTER]", "TIMEBASE=1/1000", f"START={start}", f"END={end}", f"title={title}"]
        for line in chapter.get("lines", []):
            a, b = line["start_ms"], line["end_ms"]
            if not (start <= a < end and a < b <= duration):
                raise ValueError(f"dialogue outside chapter {title}")
            if cues and a < cues[-1]["end_ms"]:
                raise ValueError(f"overlapping dialogue at {srt_time(a)}, use ASS for simultaneous voices")
            if any(not line[k].strip() or len(line[k].splitlines()) != 1 for k in ["zh", "ja"]):
                raise ValueError("expected one non-empty line per language")
            cues.append(line)
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out.parent) as tmp:
        root = Path(tmp) / "tracks"
        root.mkdir()
        (root / "chapters.ffmeta").write_text("\n".join(markers) + "\n", encoding="utf-8")
        if cues:
            for languages in [("zh", "ja"), ("zh",), ("ja",)]:
                lines = []
                for i, cue in enumerate(cues, 1):
                    lines += [str(i), f"{srt_time(cue['start_ms'])} --> {srt_time(cue['end_ms'])}"]
                    lines += [cue[key] for key in languages] + [""]
                name = "dialogue." + "-".join(languages) + ".srt"
                (root / name).write_bytes("\r\n".join(lines).encode("utf-8-sig"))
        root.rename(out)
    print(f"{len(chapters)} chapters, {len(cues)} cues")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("film", type=Path)
    p.add_argument("--out", required=True, type=Path)
    p.add_argument("--duration-ms", type=int, help="required for a film.json without runtime metadata")
    args = p.parse_args()
    try:
        data = json.loads(args.film.read_text(encoding="utf-8"))
        duration = data.get("info", {}).get("duration_ms", args.duration_ms)
        export(data, duration, args.out)
    except (KeyError, ValueError, OSError, TypeError) as error:
        p.exit(1, f"cannot export subtitles: {error}\n")
