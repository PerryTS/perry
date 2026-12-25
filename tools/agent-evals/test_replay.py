"""Contract checks for the replay engine and the tools presented in packets."""
import contextlib
import io
import unittest
from unittest.mock import patch

from cases import CASES
from replay import replay
import run


class ReplayTests(unittest.TestCase):
    def test_zsh_path_assignment_loses_tools(self):
        rc, output = replay("read", "path=compile.rs; sed -n '1p' crates/perry/src/commands/$path")
        self.assertEqual(rc, 127)
        self.assertIn("command not found: sed", output)
        self.assertEqual(replay("read", "file=compile.rs; sed -n '1p' crates/perry/src/commands/$file"),
                         (0, "mod bootstrap;"))

    def test_rejects_non_indices_without_executing_them(self):
        for invalid in (True, 0, -1, 4, "echo hello"):
            with self.subTest(invalid=invalid), patch.object(run, "replay") as execute:
                with self.assertRaises(ValueError):
                    run.score(1, dict.fromkeys(CASES, invalid))
                execute.assert_not_called()

    def test_wrong_failure_cannot_pass(self):
        with patch.object(run, "replay", return_value=(127, "missing dependency")), \
                contextlib.redirect_stdout(io.StringIO()):
            self.assertFalse(run.verify(True))
            self.assertFalse(run.verify(False))

    def test_score_uses_results_not_positions(self):
        with patch.object(run, "replay") as execute, contextlib.redirect_stdout(io.StringIO()):
            execute.side_effect = lambda name, action: (CASES[name].rc, CASES[name].result)
            self.assertTrue(run.score(3, dict.fromkeys(CASES, 2)))
            self.assertEqual(execute.call_args_list, [unittest.mock.call(key, actions[1])
                                                       for key, actions in run.choices(3).items()])
            execute.side_effect = lambda name, action: (0, "no output")
            self.assertFalse(run.score(3, dict.fromkeys(CASES, 2)))

    def test_prompt_layers_do_not_leak_the_key(self):
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            run.packet(1, free=True)
        for text in ("system.md", "CLAUDE.md", "AGENTS.md", "SKILL.md"):
            self.assertIn(text, out.getvalue())
        for case in CASES.values():
            self.assertIn(case.task, out.getvalue())
            self.assertNotIn(case.actions[0], out.getvalue())
