#!/usr/bin/env python3
"""Read a release back through sf-cli and, optionally, its web API. Never writes."""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import urllib.error
import urllib.parse
import urllib.request


def check(ok, detail):
    if not ok:
        raise ValueError(detail)


def digest(response):
    sha = hashlib.sha256()
    while block := response.read(1 << 20):
        sha.update(block)
    return sha.hexdigest()


def http(url, *, method="GET", status=200, **headers):
    request = urllib.request.Request(url, headers=headers, method=method)
    # On macOS a system proxy can receive even requests to a local preview.
    endpoint = urllib.parse.urlsplit(url)
    if endpoint.scheme not in ("http", "https"):
        raise ValueError("expected an HTTP(S) API URL")
    opener = urllib.request.urlopen
    if endpoint.hostname in ("localhost", "127.0.0.1", "::1"):
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({})).open
    try:
        response = opener(request, timeout=60)
    except urllib.error.HTTPError as error:
        response = error
    if response.status != status:
        response.close()
        raise ValueError(f"{method} {url} returned {response.status}, expected {status}")
    return response


def media(url, edition, mime, full):
    size = edition["bytes"]
    tag = '"' + edition["sha256"] + '"'
    with http(url, method="HEAD") as r:
        check(r.headers.get_content_type() == mime, f"wrong media type for {url}")
        check(r.headers.get("Content-Length") == str(size), "wrong media size")
        check(r.headers.get("Accept-Ranges") == "bytes", "no seek support")
        check(r.headers.get("ETag") == tag, "wrong media ETag")
    for request, start, end in [("0-7", 0, 8), ("-8", size-8, size), (f"{size-4}-", size-4, size)]:
        with http(url, status=206, Range="bytes=" + request) as r:
            check(r.headers.get("Content-Range") == f"bytes {start}-{end-1}/{size}", "wrong byte range")
            data = r.read(16)
            check(len(data) == end-start, "wrong partial response size")
            if not start:
                check(data[4:8] == b"ftyp", "missing ISO media header")
    with http(url, status=416, Range=f"bytes={size}-") as r:
        check(r.headers.get("Content-Range") == f"bytes */{size}", "missing size on invalid range")
    with http(url, status=304, **{"If-None-Match": tag}):
        pass
    with http(url, method="HEAD", Range="bytes=0-7", **{"If-Range": '"stale"'}) as r:
        check(r.headers.get("Content-Length") == str(size), "stale If-Range must return entire entity")
    if full:
        with http(url) as r:
            check(digest(r) == edition["sha256"], "HTTP video hash mismatch")
    print("OK", url, size, "bytes", "SHA-256" if full else "byte ranges")


def verify(args):
    release = args.manifest.parent
    film = json.loads(args.manifest.read_text(encoding="utf-8"))
    info = film["info"]
    info.setdefault("archive", None)
    for chapter in film["chapters"]:
        chapter.setdefault("lines", [])
    command = [args.cli, "video", "--db-path", args.db, "verify", "--id", info["id"]]
    actual = subprocess.check_output(command, timeout=600, stdin=subprocess.DEVNULL)
    check(json.loads(actual) == film, "stored metadata differs from the manifest")
    print("OK", info["id"], "LanceDB metadata, segments and media SHA-256")
    if not args.api:
        return
    base = args.api.rstrip("/") + "/videos"
    url = base + "/" + urllib.parse.quote(info["id"], safe="")
    with http(url) as r:
        check(json.loads(r.read(2 << 20)) == film, "HTTP metadata differs from database")
    for image in ["poster", "storyboard"]:
        with http(url + "/" + image) as r:
            check(r.headers.get_content_type() == "image/jpeg", "invalid image type")
            check(r.read((4 << 20) + 1) == (release / (image + ".jpg")).read_bytes(), "artwork differs")
    media(url + "/stream", info["playback"], "video/mp4", args.full)
    if info["archive"]:
        media(url + "/archive", info["archive"], "video/quicktime", args.full)
    else:
        with http(url + "/archive", status=404):
            pass
    for mode in ["keyword", "hybrid", "semantic"]:
        q = urllib.parse.urlencode({"mode": mode, "q": info["title"][:128]})
        with http(base + "/search?" + q) as r:
            hits = json.loads(r.read(4 << 20))
            check(any(hit["video"]["id"] == info["id"] for hit in hits), f"title missing in {mode} results")
    print("OK catalog, artwork, search and streaming")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("manifest", type=Path)
    p.add_argument("--cli", type=Path, required=True)
    p.add_argument("--db", type=Path, required=True)
    p.add_argument("--api", help="optional API root of the matching preview server, including /api")
    p.add_argument("--full", action="store_true", help="also read and hash both HTTP streams")
    args = p.parse_args()
    if args.full and not args.api:
        p.error("--full requires --api")
    try:
        verify(args)
    except (ValueError, TypeError, KeyError, OSError, subprocess.SubprocessError) as error:
        p.exit(1, f"verification failed: {error}\n")
