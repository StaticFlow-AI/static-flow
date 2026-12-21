#!/usr/bin/env python3
"""Check a frame-accurate cut list and count source time once per retained asset."""

import argparse
import csv
import json
from collections import defaultdict
from pathlib import Path


def inspect(cuts, metadata, fps):
    if fps <= 0 or fps > 240:
        raise ValueError("fps must be in 1..240")
    chapters = json.loads(metadata.read_text(encoding="utf-8"))["chapters"]
    firsts, sources = {}, {}
    counts = defaultdict(lambda: dict(sources=0, source_ms=0, trims=0, used_ms=0, frames=0))
    cursor = spans = 0
    last = None
    with cuts.open(encoding="utf-8-sig", newline="") as stream:
        for i, row in enumerate(csv.DictReader(stream), 1):
            if i > 10000:
                raise ValueError("cut list exceeds 10,000 trims")
            key, model = row["asset"], row["model"]
            scene, length, a, b, first, end = (int(row[k]) for k in
                ["chapter", "source_ms", "in_ms", "out_ms", "first_frame", "end_frame"])
            if (not key or not model or not 0 < scene <= len(chapters) or
                    not 0 <= a < b <= length or first != cursor or end <= first):
                raise ValueError(f"cut {i} has an invalid range, gap, or overlap")
            if abs((end - first) * 1000 - (b - a) * fps) > 1000:
                raise ValueError(f"cut {i} differs by over a frame, check speed changes")
            if scene < max(firsts, default=0):
                raise ValueError(f"out-of-order chapter at cut {i}")
            firsts.setdefault(scene, first)
            if last != (key, a):
                spans += 1
            cursor, last = end, (key, b)
            c = counts[model]
            if key not in sources:
                sources[key] = (model, length)
                c["sources"] += 1
                c["source_ms"] += length
            elif sources[key] != (model, length):
                raise ValueError(f"conflicting duration or model for asset {key}")
            c["used_ms"] += b - a
            c["frames"] += end - first
            c["trims"] += 1
    for i, chapter in enumerate(chapters, 1):
        if i not in firsts or abs(chapter["start_ms"] - firsts[i] * 1000 / fps) > 1:
            raise ValueError(f"chapter {i} does not start on its first frame")
    return dict(fps=fps, frames=cursor, duration_ms=round(cursor * 1000 / fps),
                chapters=len(firsts), continuous_spans=spans, by_model=dict(counts))


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("cuts", type=Path)
    p.add_argument("--film", type=Path, help="defaults to film.json next to the cut list")
    p.add_argument("--fps", type=int, required=True)
    args = p.parse_args()
    try:
        result = inspect(args.cuts, args.film or args.cuts.with_name("film.json"), args.fps)
        print(json.dumps(result, ensure_ascii=False, indent=2))
    except (KeyError, TypeError, ValueError, OSError, csv.Error) as error:
        p.exit(1, f"cannot verify timeline: {error}\n")
