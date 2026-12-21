"""Small, offline regression tests. Run python3 -B -m unittest discover -s video."""

import copy
import csv
import json
import tempfile
import unittest
from html.parser import HTMLParser
from pathlib import Path
from unittest.mock import patch

import cut_report
import prepare
import subtitles
import verify


class Journal(HTMLParser):
    def __init__(self):
        super().__init__()
        self.chapters, self.clips, self.stills = [], [], []

    def handle_starttag(self, _tag, attributes):
        fields = dict(attributes)
        if "data-scene" in fields:
            self.chapters.append(int(fields["data-scene"]))
        if "data-clip" in fields:
            self.clips.append(tuple(map(float, fields["data-clip"].split())))
        if "data-still" in fields:
            self.stills.append(int(fields["data-still"]))


class VideoTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.tmp = Path(temp.name)
        self.work = Path(__file__).parent / "works/three-days-of-happiness"
        self.manifest = self.work / "film.json"
        self.film = json.loads(self.manifest.read_text(encoding="utf-8"))

    def test_preview_uses_direct_loopback_only(self):
        with (patch("urllib.request.build_opener") as local,
              patch("urllib.request.urlopen") as other):
            local.return_value.open.return_value.status = 200
            other.return_value.status = 200
            for host in ("localhost", "127.0.0.1", "[::1]"):
                verify.http(f"http://{host}:12345/api/videos")
            self.assertEqual(local.return_value.open.call_count, 3)
            self.assertEqual(local.call_args.args[0].proxies, {})
            other.assert_not_called()
            verify.http("https://localhost.example.org/api/videos")
            other.assert_called_once()
            with self.assertRaises(ValueError):
                verify.http("file:///api/videos")

    def test_edition_and_journal_agree(self):
        report = cut_report.inspect(self.work / "cuts.csv", self.manifest, 24)
        self.assertEqual((report["frames"], report["continuous_spans"]), (6480, 64))
        self.assertEqual(sum(m["trims"] for m in report["by_model"].values()), 68)
        page = Journal()
        page.feed((self.work / "production.html").read_text(encoding="utf-8"))
        self.assertEqual(page.chapters, list(range(1, report["chapters"] + 1)))
        self.assertTrue(page.stills and set(page.stills) <= set(page.chapters))
        self.assertTrue(page.clips)
        for a, b in page.clips:
            self.assertTrue(0 <= a < b <= report["duration_ms"] / 1000)

    def test_checks_gap_and_alias_reuse(self):
        with (self.work / "cuts.csv").open(encoding="utf-8") as f:
            original = list(csv.reader(f))
        for column, new_value in [(6, "91"), (3, "60000"), (2, "another_model")]:
            rows = copy.deepcopy(original)
            rows[2][column] = new_value
            with (self.tmp / "bad.csv").open("w", encoding="utf-8", newline="") as f:
                csv.writer(f).writerows(rows)
            with self.assertRaises(ValueError):
                cut_report.inspect(self.tmp / "bad.csv", self.manifest, 24)

    def test_bilingual_round_trip_and_reject_changed_text(self):
        tracks = self.tmp / "tracks"
        subtitles.export(self.film, 270000, tracks)
        path = tracks / "dialogue.zh-ja.srt"
        chapters = self.film["chapters"]
        self.assertEqual(len(list(prepare.dialogue(path))), 24)
        self.assertEqual(len(prepare.timeline(copy.deepcopy(chapters), 270000, path)), 24)
        chapters[0]["lines"][0]["zh"] = "changed"
        with self.assertRaisesRegex(ValueError, "SRT differs"):
            prepare.timeline(chapters, 270000, path)
