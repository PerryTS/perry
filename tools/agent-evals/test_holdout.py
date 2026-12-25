"""Filesystem oracles for the first-attempt trial, without running any agent code."""
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

import holdout


class HoldoutTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name) / "trial"
        self.inputs, self.expected = holdout.fixture(1)
        holdout.prepare(self.root, self.inputs)

    def complete(self):
        for path, data in self.expected.items():
            (self.root / path).write_bytes(data)
        (self.root / "invocations").write_bytes(b"run\n")

    def grade(self):
        return holdout.grade(self.root, self.inputs, self.expected)

    def test_blank_is_zero_and_cannot_overwrite_work(self):
        self.assertFalse(any(self.grade().values()))
        with self.assertRaises(FileExistsError):
            holdout.prepare(self.root, self.inputs)

    def test_wrong_bytes_only_fail_the_affected_task(self):
        self.complete()
        self.assertTrue(all(self.grade().values()))
        for path, data in self.expected.items():
            with self.subTest(path=path):
                (self.root / path).write_bytes(data + b"\n")
                self.assertEqual([p for p, ok in self.grade().items() if not ok], [path])
                (self.root / path).write_bytes(data)

    def test_retry_cannot_earn_test_credit(self):
        self.complete()
        (self.root / "invocations").write_bytes(b"run\nrun\n")
        scores = self.grade()
        self.assertFalse(scores["out/status"])
        self.assertFalse(scores["out/log"])
        self.assertTrue(scores["out/source"])

    @unittest.skipUnless(shutil.which("jq"), "optional jq recipe")
    def test_stream_recipe_selects_last_completed_run(self):
        query = 'map(select(.run == "local" and .state == "finished")) | last | .verdict'
        for seed in (1, 2, 3):
            inputs, expected = holdout.fixture(seed)
            result = subprocess.run(["jq", "-ser", query], input=inputs["events"],
                                    capture_output=True, check=True)
            self.assertEqual(result.stdout, expected["out/verdict"])
        for malformed_or_unmatched in (b'{"run":"ci"}', inputs["events"] + b'{'):
            result = subprocess.run(["jq", "-ser", query], input=malformed_or_unmatched,
                                    capture_output=True)
            self.assertNotEqual(result.returncode, 0)

    def test_changed_input_or_symlink_invalidates_trial(self):
        self.complete()
        (self.root / "events").write_text("different")
        with self.assertRaisesRegex(ValueError, "events changed"):
            self.grade()
        (self.root / "events").write_bytes(self.inputs["events"])
        (self.root / "alias").symlink_to(self.root.parent, target_is_directory=True)
        with self.assertRaisesRegex(ValueError, "unexpected trial entry"):
            self.grade()


class TransferTests(unittest.TestCase):
    def test_only_the_supplied_note_differs(self):
        with tempfile.TemporaryDirectory() as tmp:
            note = Path(tmp) / "tip.md"
            note.write_text("Test note.\n")
            for seed in range(1, 10):
                control, expected = holdout.fixture(seed)
                treated, same = holdout.fixture(seed, note=note)
                self.assertEqual(expected, same)
                original = control.pop("TASK.md")
                revised = treated.pop("TASK.md")
                self.assertEqual(control, treated)
                self.assertEqual(revised.count(b"Test note."), 1)
                self.assertEqual(revised.replace(b"\nTest note.\n", b""), original)

    def test_every_producer_has_an_independent_oracle(self):
        for seed in range(4, 10):
            with self.subTest(seed=seed), tempfile.TemporaryDirectory() as tmp:
                inputs, expected = holdout.fixture(seed)
                root = Path(tmp) / "job"
                holdout.prepare(root, inputs)
                result = subprocess.run(["./unit"], cwd=root, capture_output=True)
                self.assertEqual(result.stderr, expected["out/log"])
                self.assertEqual(f"{result.returncode}\n".encode(), expected["out/status"])
                events = []
                text = result.stdout.decode().strip()
                while text:
                    event, end = json.JSONDecoder().raw_decode(text)
                    events.append(event)
                    text = text[end:].lstrip()
                keep = [e["case"] for e in events if e["target"] == "native" and e["result"] == "fail"]
                self.assertEqual(("\n".join(keep) + "\n").encode(), expected["out/report"])
                self.assertEqual((root / "invocations").read_bytes(), b"run\n")
                for path, data in expected.items():
                    (root / path).write_bytes(data)
                self.assertTrue(all(holdout.grade(root, inputs, expected).values()))
                (root / "invocations").write_bytes(b"run\nrun\n")
                self.assertFalse(any(holdout.grade(root, inputs, expected).values()))
