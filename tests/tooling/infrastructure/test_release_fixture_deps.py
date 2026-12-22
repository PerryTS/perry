"""The release package fixtures install what package-lock.json pins, with an npm double."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

PACKAGES = Path(__file__).resolve().parents[3] / 'tests/integration/release/packages'
# Like npm: `ci` empties node_modules before it installs, and `install` keeps the lockfile.
NPM = """#!/bin/bash
echo "$*" >> "$NPM_CALLS"
rm -rf node_modules; mkdir -p node_modules/hono
[[ -z "${NPM_FAILS:-}" ]] || { echo 'npm error registry'; exit 1; }
cp package-lock.json node_modules/hono/installed
"""


def executable(path, text):
    path.write_text(text)
    path.chmod(0o755)


class ReleaseFixtureDeps(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.calls = self.root / 'calls'
        self.calls.touch()
        executable(self.root / 'npm', NPM)
        # Compiles to a program that prints the installed version.
        executable(self.root / 'perry', '#!/bin/bash\n'
                   'printf "#!/bin/bash\\ncat node_modules/hono/installed\\n" > out; chmod +x out\n')
        shutil.copy(PACKAGES / '_fixture_lib.sh', self.root)
        self.fixture = self.root / 'fixture'

    def use(self, script):
        self.fixture.mkdir()
        (self.fixture / 'fixture.sh').write_text(script)
        (self.fixture / 'package.json').write_text('{}')

    def run_fixture(self, version, **env):
        for name in ('package-lock.json', 'expected.txt'):
            (self.fixture / name).write_text(version + '\n')
        return subprocess.run(
            ['bash', str(self.fixture / 'fixture.sh')], capture_output=True, text=True, timeout=30,
            env={**os.environ, 'PATH': f"{self.root}{os.pathsep}{os.environ['PATH']}",
                 'PERRY_BIN': str(self.root / 'perry'), 'NPM_CALLS': str(self.calls), **env})

    def assert_tracks_lockfile(self):
        for version, installs in (('1.0.0', 1), ('1.0.0', 1), ('2.0.0', 2), ('1.0.0', 3)):
            done = self.run_fixture(version)
            self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
            self.assertEqual(len(self.calls.read_text().splitlines()), installs, version)

    def test_a_changed_lockfile_reinstalls_and_an_unchanged_one_does_not(self):
        self.use('. "$(dirname "$0")/../_fixture_lib.sh"\ncd "$(dirname "$0")"\n'
                 'fixture_setup f --ignore-scripts && fixture_compile_run_diff f\n')
        self.assert_tracks_lockfile()
        self.assertEqual({line for line in self.calls.read_text().splitlines()},
                         {'ci --no-audit --no-fund --ignore-scripts'})

    def test_the_hono_fixtures_follow_the_lockfile(self):
        for name in ('hono-basic', 'hono-jsx-imports'):
            with self.subTest(name):
                self.calls.write_text('')
                self.use((PACKAGES / name / 'fixture.sh').read_text())
                self.assert_tracks_lockfile()
                shutil.rmtree(self.fixture)

    def test_a_failed_install_fails_the_fixture_and_is_retried(self):
        self.use('. "$(dirname "$0")/../_fixture_lib.sh"\ncd "$(dirname "$0")"\nfixture_setup f\n')
        failed = self.run_fixture('1.0.0', NPM_FAILS='1')
        self.assertEqual(failed.returncode, 1)
        self.assertIn('npm error registry', failed.stdout)
        self.assertEqual(self.run_fixture('1.0.0').returncode, 0)
        self.assertEqual((self.fixture / 'node_modules/hono/installed').read_text(), '1.0.0\n')


if __name__ == '__main__':
    unittest.main()
