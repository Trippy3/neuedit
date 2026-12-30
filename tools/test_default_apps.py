#!/usr/bin/env python3
"""Tests of default_apps.py, without a Mac: python3 -I tools/test_default_apps.py"""

import importlib.util
import json
import plistlib
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

spec = importlib.util.spec_from_file_location("default_apps", Path(__file__).with_name("default_apps.py"))
default_apps = importlib.util.module_from_spec(spec)
spec.loader.exec_module(default_apps)

APP = "/Applications/Neu Edit.app"
XCODE, TEXTEDIT = "/Applications/Xcode.app", "/System/Applications/TextEdit.app"


def answers(default, offered, **others):
    """The same answer for every kind of file, except for those named."""
    return {kind: others.get(kind, (default, offered)) for kind in default_apps.KINDS}


class Judge(unittest.TestCase):
    before = answers(XCODE, [XCODE, TEXTEDIT])

    def judge(self, before=None, **others):
        after = answers(XCODE, [XCODE, TEXTEDIT, APP], **others)
        return default_apps.judge(before or self.before, after, APP)

    def test_all_as_before(self):
        self.assertEqual(self.judge(), ([], []))

    def test_becomes_the_default(self):
        wrong, _ = self.judge(toml=(APP, [XCODE, APP]))
        self.assertEqual(wrong, [".toml opens with Neu Edit.app, before with Xcode.app"])

    def test_becomes_the_default_where_there_was_none(self):
        wrong, _ = self.judge(before=answers(XCODE, [XCODE], toml=(None, [])), toml=(APP, [APP]))
        self.assertEqual(wrong, [".toml opens with Neu Edit.app, before with nothing"])

    def test_a_copy_in_another_place_becomes_the_default_where_there_was_none(self):
        copy = "/private/tmp/test/Neu Edit.app"
        wrong, told = self.judge(before=answers(XCODE, [XCODE], toml=(None, [])), toml=(copy, [copy, APP]))
        self.assertEqual((wrong, told), ([".toml opens with Neu Edit.app, before with nothing"], []))

    def test_another_app_takes_over(self):
        wrong, _ = self.judge(md=(TEXTEDIT, [XCODE, TEXTEDIT, APP]))
        self.assertEqual(wrong, [".md opens with TextEdit.app, before with Xcode.app"])

    def test_the_default_is_lost(self):
        wrong, _ = self.judge(md=(None, [APP]))
        self.assertEqual(wrong, [".md opens with nothing, before with Xcode.app"])

    def test_another_app_where_there_was_none_is_only_told(self):
        wrong, told = self.judge(before=answers(XCODE, [XCODE], toml=(None, [])), toml=(TEXTEDIT, [TEXTEDIT, APP]))
        self.assertEqual((wrong, told), ([], [".toml opens with TextEdit.app, before with nothing"]))

    def test_not_offered(self):
        wrong, _ = self.judge(svg=(XCODE, [XCODE]))
        self.assertEqual(wrong, ["not offered for .svg"])

    def test_not_offered_for_what_macos_does_not_know_as_text(self):
        wrong, told = self.judge(conf=(XCODE, [XCODE]))
        self.assertEqual((wrong, told), ([], ["not offered for .conf"]))

    def test_not_offered_for_known_text(self):
        """TextEdit is offered for all that macOS knows as text, so this app has to be, too."""
        for kind in ("conf", "md"):
            with self.subTest(kind):
                self.assertEqual(self.judge(**{kind: (XCODE, [XCODE, TEXTEDIT])}), ([f"not offered for .{kind}"], []))

    def test_known_before_it_was_told_of(self):
        wrong, _ = self.judge(before=answers(XCODE, [XCODE], svg=(XCODE, [XCODE, APP])))
        self.assertEqual(wrong, ["offered for .svg before macOS was told of it"])


class Ask(unittest.TestCase):
    def ask(self, told):
        done = subprocess.CompletedProcess([], 0, stdout=json.dumps(told))
        with tempfile.TemporaryDirectory() as folder, mock.patch.object(default_apps.subprocess, "run", return_value=done):
            return default_apps.ask(Path(folder))

    def test_every_kind_is_answered_for(self):
        told = [[XCODE, [XCODE]]] * len(default_apps.KINDS)
        self.assertEqual(self.ask(told), answers(XCODE, [XCODE]))

    def test_answers_are_missing_or_too_many(self):
        for count in (0, len(default_apps.KINDS) - 1, len(default_apps.KINDS) + 1):
            with self.subTest(count), self.assertRaises(SystemExit) as stopped:
                self.ask([[XCODE, [XCODE]]] * count)
            self.assertIn(f"{count} answers for {len(default_apps.KINDS)} files", str(stopped.exception))


class Update(unittest.TestCase):
    """From a Mac without Neu Edit, over an older version, to the newer one."""
    clean = answers(XCODE, [XCODE, TEXTEDIT])
    there = answers(XCODE, [XCODE, TEXTEDIT, APP])

    def test_all_as_before(self):
        self.assertEqual(default_apps.compare([self.clean, self.there, self.there], APP), ([], []))

    def test_what_is_wrong_names_the_step(self):
        taken = answers(XCODE, [XCODE, TEXTEDIT, APP], png=(APP, [APP]))
        wrong, _ = default_apps.compare([self.clean, self.there, taken], APP)
        self.assertEqual(wrong, ["step 2: .png opens with Neu Edit.app, before with Xcode.app"])

    def test_the_older_version_alone_is_wrong(self):
        taken = answers(XCODE, [XCODE, TEXTEDIT, APP], png=(APP, [APP]))
        wrong, _ = default_apps.compare([self.clean, taken, self.there], APP)
        self.assertEqual(wrong, ["step 1: .png opens with Neu Edit.app, before with Xcode.app"])

    def test_it_was_there_at_the_start(self):
        """Then nothing is known about the time before it."""
        wrong, _ = default_apps.compare([self.there, self.there], APP)
        self.assertEqual(len(wrong), len(default_apps.KINDS))

    def test_a_copy_in_another_place_was_there_at_the_start(self):
        copy = answers(XCODE, [XCODE, TEXTEDIT, "/Volumes/Neu Edit/Neu Edit.app"])
        wrong, _ = default_apps.compare([copy, self.there], APP)
        self.assertEqual(len(wrong), len(default_apps.KINDS))

    def test_a_copy_in_another_place_was_the_default_at_the_start(self):
        copy = answers(XCODE, [XCODE, TEXTEDIT], md=("/Volumes/Neu Edit/Neu Edit.app", [XCODE]))
        wrong, _ = default_apps.compare([copy, self.there], APP)
        self.assertEqual(wrong, ["offered for .md at the start"])

    def test_an_update_changes_what_the_older_version_left(self):
        """Not wrong where nothing opened it at the start: macOS chose both times. It has to be seen, though."""
        clean = answers(XCODE, [XCODE, TEXTEDIT], toml=(None, []))
        older = answers(XCODE, [XCODE, TEXTEDIT, APP], toml=(TEXTEDIT, [TEXTEDIT, APP]))
        for now, called in ((None, "nothing"), (XCODE, "Xcode.app")):
            newer = answers(XCODE, [XCODE, TEXTEDIT, APP], toml=(now, [TEXTEDIT, APP]))
            with self.subTest(called):
                wrong, told = default_apps.compare([clean, older, newer], APP)
                self.assertEqual(wrong, [])
                self.assertIn(f"step 2: .toml opens with {called}, after step 1 with TextEdit.app", told)

    def test_an_update_gives_a_copy_in_another_place_what_had_no_default(self):
        copy = "/private/tmp/test/Neu Edit.app"
        clean = answers(XCODE, [XCODE, TEXTEDIT], toml=(None, []))
        older = answers(XCODE, [XCODE, TEXTEDIT, APP], toml=(TEXTEDIT, [TEXTEDIT, APP]))
        newer = answers(XCODE, [XCODE, TEXTEDIT, APP], toml=(copy, [copy, TEXTEDIT, APP]))
        wrong, _ = default_apps.compare([clean, older, newer], APP)
        self.assertEqual(wrong, ["step 2: .toml opens with Neu Edit.app, before with nothing"])

    def test_a_copy_in_another_place_becomes_the_default(self):
        copy = "/private/tmp/work/Neu Edit.app"
        wrong, _ = default_apps.compare([self.clean, answers(XCODE, [XCODE, TEXTEDIT, APP], md=(copy, [copy, APP]))], APP)
        self.assertEqual(wrong, ["step 1: .md opens with Neu Edit.app, before with Xcode.app"])

    def test_a_record_comes_back_as_it_was(self):
        with tempfile.TemporaryDirectory() as folder, mock.patch.object(default_apps, "ask", return_value=self.there):
            file = Path(folder, "after.json")
            default_apps.record(file)
            self.assertEqual(default_apps.read(file), self.there)

    def test_a_record_waits_until_macos_offers_the_app(self):
        told = mock.Mock(side_effect=[self.clean, self.clean, self.there, self.there])
        with tempfile.TemporaryDirectory() as folder, mock.patch.object(default_apps, "ask", told), \
                mock.patch.object(default_apps.time, "sleep"):
            default_apps.record(Path(folder, "1.json"), APP)
            self.assertEqual(default_apps.read(Path(folder, "1.json")), self.there)

    def test_a_record_of_an_app_that_is_never_offered_is_made(self):
        with tempfile.TemporaryDirectory() as folder, mock.patch.object(default_apps, "ask", return_value=self.clean), \
                mock.patch.object(default_apps.time, "sleep"):
            default_apps.record(Path(folder, "1.json"), APP)
            self.assertEqual(default_apps.read(Path(folder, "1.json")), self.clean)

    def test_a_record_without_every_kind_is_refused(self):
        with tempfile.TemporaryDirectory() as folder:
            file = Path(folder, "before.json")
            file.write_text(json.dumps({"png": [XCODE, [XCODE]]}))
            with self.assertRaises(SystemExit):
                default_apps.read(file)


class Records(unittest.TestCase):
    """One from the start, and one after each version that was installed."""

    def read_all(self, names, steps):
        with tempfile.TemporaryDirectory() as folder:
            for number, name in enumerate(names):
                Path(folder, name).write_text(json.dumps(answers(f"/{number}.app", [])))
            return [record["png"][0] for record in default_apps.read_all(folder, steps)]

    def test_all_are_there(self):
        self.assertEqual(self.read_all(["0.json", "1.json"], 1), ["/0.app", "/1.app"])
        self.assertEqual(self.read_all(["0.json", "1.json", "2.json"], 2), ["/0.app", "/1.app", "/2.app"])

    def test_one_is_missing_or_too_many(self):
        for names, steps in ((["0.json", "1.json"], 2), (["0.json", "2.json"], 2), (["1.json", "2.json"], 2),
                             (["0.json"], 1), (["0.json", "1.json", "2.json"], 1), ([], 1)):
            with self.subTest(names=names, steps=steps), self.assertRaises(SystemExit) as stopped:
                self.read_all(names, steps)
            self.assertIn(f"{steps + 1} records", str(stopped.exception))


class Declaration(unittest.TestCase):
    def test_no_type_is_declared(self):
        """With one, macOS forgets which app someone chose for the files of that type."""
        info = plistlib.loads((Path(__file__).parents[1] / "packaging/macos/Info.plist").read_bytes())
        declared = {"UTImportedTypeDeclarations", "UTExportedTypeDeclarations"} & info.keys()
        self.assertEqual(declared, set())


if __name__ == "__main__":
    unittest.main()
