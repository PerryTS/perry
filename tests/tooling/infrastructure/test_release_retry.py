"""Which nightly release runs scripts/release/release_retry.py repeats, on saved API data."""
import contextlib
import copy
import io
import json
import re
import subprocess
import sys
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / 'scripts/release'))

import release_retry as retry

# The jobs keep only the fields the decision reads, and at most one step each.
SAVED = json.loads((ROOT / 'tests/fixtures/scripts/release_retry_runs.json').read_text())
LOST_BUILD = '51797855858'
LOST_CROSS = '51955548444'
MIXED = '52118488108'


def saved(key):
    data = copy.deepcopy(SAVED[key])
    notes = {int(job): texts for job, texts in data['annotations'].items()}
    return data['run'], data['jobs'], notes


def decide(run, jobs, notes, newest=None):
    return retry.decide(run, newest or run['id'], jobs, notes)


def named(jobs, prefix):
    return next(job for job in jobs if job['name'].startswith(prefix))


class DecisionTests(unittest.TestCase):
    def refused(self, reason, run, jobs, notes, **kwargs):
        repeat, why = decide(run, jobs, notes, **kwargs)
        self.assertFalse(repeat, why)
        self.assertIn(reason, why)

    def test_runs_where_only_runners_were_missing_are_repeated(self):
        for key, count in ((LOST_BUILD, 1), (LOST_CROSS, 2)):
            repeat, why = decide(*saved(key))
            self.assertTrue(repeat, why)
            self.assertEqual(why.count('(cancelled)'), count)

    def test_a_real_failure_beside_them_stops_the_repeat(self):
        self.refused('build-wasi / runtime (failure)', *saved(MIXED))

    def test_a_real_failure_alone_is_not_repeated(self):
        run, jobs, _ = saved(MIXED)
        jobs = [job for job in jobs if job['conclusion'] != 'cancelled']
        self.refused('another reason', run, jobs, {})

    def test_a_run_a_person_cancelled_is_not_repeated(self):
        run, jobs, notes = saved(LOST_CROSS)
        run['conclusion'] = 'cancelled'
        self.refused('completed / cancelled', run, jobs, notes)

    def test_a_queued_job_a_person_cancelled_is_not_a_job_without_a_runner(self):
        run, jobs, notes = saved(LOST_BUILD)
        for job_id in notes:
            notes[job_id] = ['The run was canceled by @someone.']
        self.refused('another reason', run, jobs, notes)

    def test_a_timed_out_job_is_not_a_job_without_a_runner(self):
        run, jobs, notes = saved(LOST_BUILD)
        job = named(jobs, 'prime-macos')
        job['conclusion'] = 'cancelled'
        notes[job['id']] = ['The job has exceeded the maximum execution time of 6h0m0s']
        self.refused('prime-macos-x86_64-cache (cancelled)', run, jobs, notes)

    def test_the_attempt_limit(self):
        run, jobs, notes = saved(LOST_BUILD)
        run['run_attempt'] = 2
        self.assertTrue(decide(run, jobs, notes)[0])
        run['run_attempt'] = 3
        self.refused('attempt 3 of 3', run, jobs, notes)

    def test_a_run_that_is_already_repeating_is_left_alone(self):
        run, jobs, notes = saved(LOST_BUILD)
        run.update(status='in_progress', conclusion=None)
        self.refused('in_progress', run, jobs, notes)

    def test_an_older_nightly_is_left_alone(self):
        self.refused('newer nightly', *saved(LOST_BUILD), newest=1)

    def test_a_stable_release_is_never_repeated(self):
        run, jobs, notes = saved(LOST_BUILD)
        for event in ('release', 'workflow_dispatch'):
            run['event'] = event
            self.refused('only the nightly', run, jobs, notes)

    def test_nothing_is_repeated_once_a_publishing_job_ran(self):
        for name in ('create-nightly', 'publish-assets', 'a-job-added-later'):
            run, jobs, notes = saved(LOST_BUILD)
            named(jobs, 'create-nightly').update(name=name, conclusion='success', runner_id=7)
            self.refused(name, run, jobs, notes)


class CommandTests(unittest.TestCase):
    def run_main(self, *flags, denied=False):
        run, jobs, notes = saved(LOST_CROSS)
        posts = []

        def fake(args, **_):
            path = args[-1]
            if 'POST' in args:
                posts.append(path)
                if denied:
                    raise subprocess.CalledProcessError(1, args, '', 'gh: Resource not accessible by integration (HTTP 403)')
                data = {}
            elif path.endswith('/annotations'):
                data = [{'message': text} for text in notes[int(path.split('/')[-2])]]
            elif '/jobs?' in path:
                data = [{'jobs': jobs[:3]}, {'jobs': jobs[3:]}]
            elif '/workflows/' in path:
                data = {'workflow_runs': [{'id': run['id']}]}
            else:
                data = run
            return subprocess.CompletedProcess(args, 0, json.dumps(data), '')

        out, err = io.StringIO(), io.StringIO()
        with patch.object(subprocess, 'run', fake), patch.dict('os.environ'), \
                patch.object(sys, 'argv', ['release_retry.py', '--repo', 'o/r', '--run-id', LOST_CROSS, *flags]), \
                contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            retry.os.environ.pop('GITHUB_STEP_SUMMARY', None)
            code = retry.main()
        return code, posts, out.getvalue(), err.getvalue()

    def test_apply_asks_once_and_a_dry_run_never(self):
        code, posts, out, _ = self.run_main('--apply')
        self.assertEqual((code, posts), (0, [f'repos/o/r/actions/runs/{LOST_CROSS}/rerun-failed-jobs']))
        self.assertIn('Attempt 2 of 3 requested', out)
        code, posts, out, _ = self.run_main()
        self.assertEqual((code, posts), (0, []))
        self.assertIn('would be requested', out)

    def test_no_permission_is_a_red_job_that_does_not_insist(self):
        code, posts, out, err = self.run_main('--apply', denied=True)
        self.assertEqual((code, len(posts), out), (1, 1, ''))
        self.assertIn('HTTP 403', err)


class WorkflowTests(unittest.TestCase):
    """Names that two files must agree on, read as text: the test needs no YAML parser."""

    def setUp(self):
        self.release = (ROOT / '.github/workflows' / retry.WORKFLOW).read_text()
        self.retry = (ROOT / '.github/workflows/release-retry.yml').read_text()

    def test_the_listener_names_the_release_workflow_and_the_same_limit(self):
        name = re.search(r'^name: (.+)$', self.release, re.M)[1]
        self.assertIn(f'    workflows:\n      - {name}\n', self.retry)
        self.assertIn(f'run_attempt < {retry.MAX_ATTEMPTS} &&', self.retry)

    def test_every_build_job_exists_and_none_publishes(self):
        jobs = dict(re.findall(r'^  ([\w-]+):\n((?:(?:    .*|  #.*)?\n)+)', self.release.split('\njobs:\n')[1], re.M))
        self.assertLessEqual(retry.BUILD_JOBS, set(jobs))
        publishing = {name for name, body in jobs.items()
                      if re.search(r'^ +(gh release (create|upload)|npm publish) ', body, re.M)}
        self.assertLessEqual({'create-nightly', 'publish-assets', 'npm-publish'}, publishing)
        self.assertEqual(retry.BUILD_JOBS & publishing, set())


if __name__ == '__main__':
    unittest.main()
