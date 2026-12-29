"""python3 -I tools/test_page_probe.py: when an SVG that is not seen is no error, and when it is."""

import io
import os
import struct
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import app_check  # noqa: E402
import drawings  # noqa: E402
import page_probe  # noqa: E402
from page_probe import MISSING, NOT_SHOWN, RIGHT, SHOWN, UNCLEAR  # noqa: E402

LOGGED = ["E  page_probe[1:2] [com.apple.WebKit:Layers] WebContent[3] IOSurface creation failed for size: (120 200)"]


def bmp(rows, upside_down=True):
    """A picture of 32 bits. Mostly the lowest row comes first."""
    data = b"".join(bytes((b, g, r, 255)) for row in (rows[::-1] if upside_down else rows) for r, g, b in row)
    height = len(rows) if upside_down else -len(rows)
    return (struct.pack("<2sIHHI", b"BM", 54 + len(data), 0, 0, 54)
            + struct.pack("<IiiHHIIiiII", 40, len(rows[0]), height, 1, 32, 0, len(data), 0, 0, 0, 0) + data)


class Colors(unittest.TestCase):
    def test_names_what_a_picture_has_at_a_place(self):
        red, green, blue, yellow = (250, 40, 30), (30, 240, 20), (10, 20, 240), (250, 250, 60)
        for upside_down in (True, False):
            picture = bmp([[red, green], [blue, yellow]], upside_down)
            found = [page_probe.color_at(picture, x, y) for y in (0.1, 0.9) for x in (0.1, 0.9)]
            self.assertEqual(found, ["red", "green", "blue", "yellow"])

    def test_the_page_behind_and_grays_have_no_name(self):
        for color in ((0xee, 0xe8, 0xd5), (0x07, 0x36, 0x42), (0, 0, 0), (255, 255, 255), (128, 128, 128)):
            self.assertIsNone(page_probe.color_at(bmp([[color]]), 0.5, 0.5), color)


class Judge(unittest.TestCase):
    def test_a_mac_that_shows_the_page(self):
        self.assertEqual(page_probe.judge(RIGHT, RIGHT, LOGGED), SHOWN)

    def test_a_mac_that_does_not(self):
        self.assertEqual(page_probe.judge(MISSING, RIGHT, LOGGED), NOT_SHOWN)

    def test_anything_else_is_no_excuse(self):
        nothing = dict.fromkeys(RIGHT)
        others = [line.replace("page_probe", "neuedit") for line in LOGGED]
        for what, given in {
            "nothing on the screen": (nothing, RIGHT, LOGGED),
            "only one of the two": ({**RIGHT, "img": "blue"}, RIGHT, LOGGED),
            "not in WebKit's own picture": (MISSING, MISSING, LOGGED),
            "nothing logged": (MISSING, RIGHT, []),
            "logged for another app only": (MISSING, RIGHT, others),
        }.items():
            with self.subTest(what):
                self.assertEqual(page_probe.judge(*given), UNCLEAR)

    def test_a_probe_that_cannot_run_is_no_excuse(self):
        with tempfile.TemporaryDirectory() as folder, redirect_stdout(io.StringIO()):
            for error in (FileNotFoundError("clang"), page_probe.subprocess.TimeoutExpired("page_probe", 60)):
                with mock.patch.object(page_probe.subprocess, "run", side_effect=error):
                    self.assertEqual(page_probe.probe(Path(folder)), UNCLEAR)


class Told(unittest.TestCase):
    """What `app_check.py` makes of it."""

    def told(self, found, blank, version="27.0.1", where="true", probed=NOT_SHOWN):
        check = app_check.Check.__new__(app_check.Check)
        check.name, check.folder, check.results, check.unseen = "Neu Edit", Path("/nowhere"), {}, ()
        done = mock.Mock(stdout=version + "\n")
        with (mock.patch.object(app_check, "PLANNED", app_check.DRAWINGS), mock.patch.object(app_check, "run", return_value=done),
              mock.patch.dict(os.environ, {"GITHUB_ACTIONS": where, "GITHUB_STEP_SUMMARY": ""}),
              mock.patch.object(page_probe, "probe", return_value=probed) as probe, redirect_stdout(io.StringIO()) as said):
            check.tell_drawings(found, blank)
            return check.sum_up(True), said.getvalue(), probe.call_count

    def test_seen_and_right(self):
        for version in ("15.8.3", "26.7.3", "27.0.1"):
            code, said, probes = self.told((True, True, True), False, version)
            self.assertEqual((code, probes), (0, 0))
            self.assertIn("3 passed, 0 failed, 0 not tried, of 3\n", said)

    def test_unseen_is_told_and_is_no_success(self):
        code, said, _ = self.told((False, False, False), True)
        self.assertEqual(code, 0)
        self.assertIn("0 passed, 0 failed, 0 not tried, of 3; 3 UNSEEN here", said)
        self.assertNotIn("PASS", said)
        self.assertIn("::warning::", said)
        for name in app_check.DRAWINGS:
            self.assertIn(f"UNSEEN  {name}", said)

    def test_everything_else_fails(self):
        nothing = (False, False, False)
        for what, given in {
            "macOS 15": (nothing, True, "15.8.3"),
            "macOS 26": (nothing, True, "26.7.3"),
            "a real Mac": (nothing, True, "27.3.1", ""),
            "this Mac shows such pages": (nothing, True, "27.0.1", "true", SHOWN),
            "nobody knows why": (nothing, True, "27.0.1", "true", UNCLEAR),
            "a wrong color, or the file was changed": (nothing, False),
            "one was seen": ((True, False, False), False),
        }.items():
            with self.subTest(what):
                code, said, _ = self.told(*given)
                self.assertEqual(code, 1)
                self.assertNotIn("UNSEEN", said)


class Samples(unittest.TestCase):
    def test_are_what_someone_is_told_to_open(self):
        with tempfile.TemporaryDirectory() as name:
            files = drawings.write(Path(name))
            self.assertTrue(all(file.is_file() for file in files.values()))
            tries = files["tries.svg"].read_text(encoding="utf-8")
            for part in ("<script>", "onerror=", f"file://{name}/red.svg", "neuedit://", "@import", "<iframe"):
                self.assertIn(part, tries)
        for name in ("red.svg", "tries.svg", "edited.svg"):
            self.assertIn(name, drawings.__doc__)


if __name__ == "__main__":
    unittest.main()
