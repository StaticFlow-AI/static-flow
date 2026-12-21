#!/usr/bin/env python3
"""Prepare a StaticFlow video release. No database or network access."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import tempfile


def require(condition, message):
    if not condition:
        raise ValueError(message)


def run(*args, timeout=180):
    return subprocess.run(args, check=True, timeout=timeout, stdin=subprocess.DEVNULL,
                          stdout=subprocess.PIPE).stdout


def probe(path):
    require(path.is_file() and 12 <= path.stat().st_size <= 1 << 30,
            f"{path} must be a regular file of at most 1 GiB")
    result = json.loads(run("ffprobe", "-v", "error", "-protocol_whitelist", "file",
                            "-show_entries", "stream=codec_name,codec_type,width,height,pix_fmt,"
                            "duration,start_time,channels:format=duration", "-of", "json", path))
    videos = [s for s in result["streams"] if s["codec_type"] == "video"]
    audio = [s for s in result["streams"] if s["codec_type"] == "audio"]
    require(len(videos) == 1 and audio, f"{path} needs one video track and audio")
    video = videos[0]
    duration = float(video.get("duration", result["format"]["duration"]))
    require(0 < duration <= 86400 and abs(float(video.get("start_time", 0))) < .1,
            f"{path} must start at zero and have a known duration")
    for stream in audio:
        require(abs(float(stream.get("duration", duration)) - duration) <= .15,
                f"soundtrack duration differs from picture in {path}")
    return video, audio, round(duration * 1000)


def edition(path, label):
    h = hashlib.sha256()
    with path.open("rb") as source:
        for block in iter(lambda: source.read(1 << 20), b""):
            h.update(block)
    return dict(sha256=h.hexdigest(), bytes=path.stat().st_size, label=label)


def timestamp(text):
    h, m, s, ms = map(int, re.split("[:,.]", text))
    require(0 <= m < 60 and 0 <= s < 60 and 0 <= ms < 1000, "invalid SRT time")
    return ((h * 60 + m) * 60 + s) * 1000 + ms


def dialogue(path):
    """Each SRT cue contains one Chinese line and one Japanese line."""
    require(path.stat().st_size <= 1 << 20, "SRT exceeds 1 MiB")
    for block in re.split(r"\n\s*\n", path.read_text(encoding="utf-8-sig").strip()):
        number, times, zh, ja = block.splitlines()
        start, end = map(timestamp, times.split(" --> "))
        require(number.isdigit() and start < end and zh.strip() and ja.strip(), "invalid SRT cue")
        yield dict(start_ms=start, end_ms=end, zh=zh.strip(), ja=ja.strip())


def timeline(chapters, duration, srt):
    require(1 <= len(chapters) <= 256 and chapters[0]["start_ms"] == 0,
            "expected 1–256 chapters starting at 0")
    if srt:
        cues = list(dialogue(srt))
        require(all(0 <= c["start_ms"] < c["end_ms"] <= duration for c in cues),
                "dialogue extends beyond the video")
    shots = []
    ends = [c["start_ms"] for c in chapters[1:]] + [duration]
    for chapter, end in zip(chapters, ends):
        start = chapter["start_ms"]
        frame = chapter.pop("still_ms", (start + end) // 2)
        require(type(start) is int and type(frame) is int and start <= frame < end,
                f"check the timeline at {chapter['title']}")
        shots.append(frame)
        if srt:
            lines = [c for c in cues if start <= c["start_ms"] < end]
            require("lines" not in chapter or chapter["lines"] == lines,
                    f"SRT differs from saved dialogue at {chapter['title']}")
            chapter["lines"] = lines
        for line in chapter.get("lines", []):
            require(start <= line["start_ms"] < end and line["start_ms"] < line["end_ms"] <= duration,
                    f"invalid dialogue at {chapter['title']}")
    return shots


def storyboard(path, shots, target):
    # Decode once. Select the first frame at/after each target presentation timestamp.
    select = "+".join(f"eq(selected_n,{i})*gte(t,{t/1000:.3f})" for i, t in enumerate(shots))
    rows = (len(shots) + 3) // 4
    filters = (f"select='{select}',scale=240:135:force_original_aspect_ratio=decrease,"
               f"pad=240:135:(ow-iw)/2:(oh-ih)/2,setsar=1,format=yuvj444p,tile=4x{rows}")
    run("ffmpeg", "-nostdin", "-v", "error", "-xerror", "-threads", "2",
        "-protocol_whitelist", "file", "-i", path, "-filter_threads", "1",
        "-vf", filters, "-frames:v", "1", "-q:v", "3", "-threads", "1", "-update", "1", target)
    require(target.is_file() and target.stat().st_size <= 4 << 20, "missing or oversized storyboard")


def prepare(args):
    require(args.metadata.stat().st_size <= 1 << 20, "metadata exceeds 1 MiB")
    info = json.loads(args.metadata.read_text(encoding="utf-8"))
    chapters = info.pop("chapters")
    video, audio, duration = probe(args.mp4)
    require(args.mp4.suffix.lower() == ".mp4" and video["codec_name"] == "h264"
            and video["pix_fmt"] == "yuv420p" and audio[0]["codec_name"] == "aac",
            "web playback requires H.264 yuv420p with AAC audio in MP4")
    info.update(width=video["width"], height=video["height"], duration_ms=duration,
                playback=edition(args.mp4, info.pop("playback_label")))
    label = info.pop("archive_label", None)
    require(bool(label) == bool(args.mov), "supply an archive label and MOV together")
    if args.mov:
        require(args.mov.suffix.lower() == ".mov" and abs(probe(args.mov)[2] - duration) <= 50,
                "MOV must use the MP4 timeline")
        info["archive"] = edition(args.mov, label)
    shots = timeline(chapters, duration, args.srt)
    if args.stills_from:
        require(abs(probe(args.stills_from)[2] - duration) <= 50, "stills timeline differs")
    if args.decode:
        for path in filter(None, (args.mp4, args.mov)):
            run("ffmpeg", "-v", "error", "-nostdin", "-xerror", "-threads", "2",
                "-protocol_whitelist", "file", "-i", path, "-map", "0:v:0", "-map", "0:a",
                "-f", "null", "-", timeout=3600)
    require(args.poster.stat().st_size <= 4 << 20, "poster exceeds 4 MiB")
    poster = args.poster.read_bytes()
    require(poster.startswith(b"\xff\xd8\xff") and poster.endswith(b"\xff\xd9"), "expected JPEG poster")
    require(not args.out.exists(), "output already exists, use a fresh directory")
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=args.out.parent) as tmp:
        root = Path(tmp) / "release"
        root.mkdir()
        storyboard(args.stills_from or args.mp4, shots, root / "storyboard.jpg")
        (root / "poster.jpg").write_bytes(poster)
        (root / "manifest.json").write_text(json.dumps(dict(info=info, chapters=chapters),
                                                       ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        root.rename(args.out)
    print(f"{info['id']}  {duration / 1000:.3f}s  {len(shots)} chapters")
    for role in ("playback", "archive"):
        if role in info:
            print(role, info[role]["bytes"], info[role]["sha256"])
    cmd = ["import", "--manifest", args.out / "manifest.json", "--poster", args.out / "poster.jpg",
           "--storyboard", args.out / "storyboard.jpg", "--file", args.mp4]
    if args.mov:
        cmd.extend(["--archive", args.mov])
    print('"$SF_CLI" video --db-path "$CONTENT_DB" ' + shlex.join(map(os.fspath, cmd)))


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("metadata", type=Path, help="editorial film.json")
    for flag in ("mp4", "poster", "out"):
        p.add_argument("--" + flag, type=Path, required=True)
    p.add_argument("--mov", type=Path)
    p.add_argument("--srt", type=Path, help="import or cross-check bilingual dialogue")
    p.add_argument("--stills-from", type=Path, help="same edit without burnt-in text")
    p.add_argument("--decode", action="store_true", help="decode all picture and audio tracks")
    try:
        prepare(p.parse_args())
    except (KeyError, ValueError, TypeError, OSError, subprocess.SubprocessError) as error:
        p.exit(1, f"prepare failed: {error}\n")
