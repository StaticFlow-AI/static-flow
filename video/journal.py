#!/usr/bin/env python3
"""Export a reviewed journal with inline artwork next to the release MP4."""

import argparse
import base64
import hashlib
import html
import json
from pathlib import Path
from urllib.parse import quote

FRONT = Path(__file__).resolve().parents[1] / "crates/frontend"
THEME = """
:root {color-scheme:light;--bg:#faf9f5;--surface-sunk:#f0eee6;--code-bg:#f0eee6;
--text:#141413;--text-2:#3d3d3a;--muted:#5e5d59;--primary:#c96442;--link:#b5573a;
--primary-soft:#f4e4dc;--border:#14141317;--border-strong:#14141329;
--font-sans:Inter,-apple-system,BlinkMacSystemFont,"PingFang SC","Hiragino Sans GB",sans-serif;
--font-serif:"Source Serif 4","Iowan Old Style","Songti SC","Noto Serif SC",Georgia,serif;
--font-mono:"SFMono-Regular",Consolas,"Liberation Mono",monospace}
@media(prefers-color-scheme:dark){:root{color-scheme:dark;--bg:#141413;--surface-sunk:#252522;
--code-bg:#272725;--text:#f0eee6;--text-2:#dddcd6;--muted:#b4b2ab;--primary:#e28c6e;
--link:#ed9a78;--primary-soft:#57382b;--border:#ffffff21;--border-strong:#ffffff38}}
body{background:var(--bg);color:var(--text);margin:0;font-family:var(--font-sans)}
main,.local-title{box-sizing:border-box}
.local-title{max-width:760px;border-bottom:1px solid var(--border-strong);padding-bottom:1rem;
margin:auto;display:flex;align-items:baseline;justify-content:space-between}
.local-title strong{font:600 1.35rem/1.2 var(--font-serif);letter-spacing:-.04em}
.local-title a{font-size:.9rem;color:var(--link);text-decoration:none}
"""


def literal(text):
    return json.dumps(text, ensure_ascii=False).replace("<", r"\u003c")


def jpeg(path):
    if path.stat().st_size > 4 << 20:
        raise ValueError("image exceeds 4 MiB")
    return "data:image/jpeg;base64," + base64.b64encode(path.read_bytes()).decode("ascii")


def export(work, release, mp4, out):
    data = (release / "manifest.json").read_text(encoding="utf-8")
    info = json.loads(data)["info"]
    if info["id"] != work.name or out.parent.resolve() != mp4.resolve().parent:
        raise ValueError("match the work ID and place the HTML next to the MP4")
    if out.suffix.lower() != ".html" or out.is_symlink():
        raise ValueError("expected a new .html file")
    h = hashlib.sha256()
    with mp4.open("rb") as file:
        for chunk in iter(lambda: file.read(1024 * 1024), b""):
            h.update(chunk)
    if h.hexdigest() != info["playback"]["sha256"]:
        raise ValueError("wrong playback file")
    poster, sheet = (jpeg(release / p) for p in ("poster.jpg", "storyboard.jpg"))
    article = (work / "production.html").read_text(encoding="utf-8")
    cuts = (work / "cuts.csv").read_text(encoding="utf-8")
    js = (FRONT / "src/pages/video/journal.js").read_text(encoding="utf-8")
    css = (FRONT / "journal.css").read_text(encoding="utf-8")
    src = "./" + quote(mp4.name)
    page = f"""<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>{html.escape(info["title"])} · 制作实录 · StaticFlow</title>
<style>{THEME}{css}</style></head>
<body><main class="film-journal">
<header class="local-title"><strong>StaticFlow</strong><a href="{src}">打开成片 ↗</a></header>
<div id="article">{article}</div></main>
<script type="module">
{js}
const root = document.getElementById("article");
mountJournal(root,root.innerHTML,{literal(data)},{literal(cuts)},{literal(src)},
{literal(poster)},{literal(sheet)});
</script></body></html>"""
    with out.open("x", encoding="utf-8") as file:
        file.write(page)
    print(out)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("work", type=Path)
    cli.add_argument("release", type=Path)
    cli.add_argument("mp4", type=Path)
    cli.add_argument("--out", required=True, type=Path)
    args = cli.parse_args()
    export(args.work, args.release, args.mp4, args.out)
