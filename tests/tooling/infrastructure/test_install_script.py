"""Which release packaging/install.sh picks, with GitHub's answers stubbed."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parents[3] / 'packaging/install.sh'
NIGHTLY = 'nightly-v0.7.0-20261230-r1a1-g01234567'


def release(tag, prerelease=False):
    return {'tag_name': tag, 'name': tag, 'draft': False, 'prerelease': prerelease,
            'assets': [{'name': 'perry.tar.gz'}],
            'body': 'notes that quote\n"tag_name": "v9.9.9",\n"prerelease": false,'}


class InstallScript(unittest.TestCase):
    def pick(self, *args, latest='v0.6.1', listed, present, indent=2):
        """The version the script chose, or None. It ends at the download, before it installs."""
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            tmp = root.as_posix()
            (root / 'latest').write_text(json.dumps(release(latest), indent=indent) + '\n')
            (root / 'list').write_text(json.dumps(listed, indent=indent) + '\n')
            for item in [release(latest), *listed]:
                (root / item['tag_name']).write_text(json.dumps(item, sort_keys=True))
            curl = root / 'curl'
            curl.write_text(f'''#!/bin/sh
for url; do :; done
case "$*" in
  *releases/latest*) cat {tmp}/latest ;;
  */tags/*) cat {tmp}/"${{url##*/}}" ;;
  *per_page*) cat {tmp}/list ;;
  *-fsSLI*) for tag in {' '.join(present)}; do
      case "$url" in */download/$tag/*) printf 200; exit 0 ;; esac
    done; printf 404; exit 22 ;;
  *) exit 7 ;;
esac
''')
            curl.chmod(0o755)
            # The script serves macOS and Linux; the release it picks does not depend on the host.
            uname = root / 'uname'
            uname.write_text('#!/bin/sh\n[ "$1" = -m ] && echo x86_64 || echo Linux\n')
            uname.chmod(0o755)
            result = subprocess.run(['sh', str(SCRIPT), *args], capture_output=True, text=True, timeout=30,
                                    env={**os.environ, 'PATH': str(root) + os.pathsep + os.environ['PATH']})
            self.assertNotEqual(result.returncode, 0)
            chosen = [line for line in result.stdout.splitlines() if line.startswith('Using version: ')]
            self.assertEqual(result.returncode, 7 if chosen else 1, result.stdout + result.stderr)
            return chosen[0].removeprefix('Using version: ') if chosen else None

    def test_a_newer_nightly_is_not_picked(self):
        releases = [release(NIGHTLY, True), release('v0.6.2-rc.1', True), release('v0.6.1'), release('v0.6.0')]
        present = [NIGHTLY, 'v0.6.2-rc.1', 'v0.6.1', 'v0.6.0', 'v9.9.9']
        self.assertEqual(self.pick(listed=releases, present=present), 'v0.6.1')
        # A stable release whose files are not there yet, then a page of nightlies only.
        self.assertEqual(self.pick(listed=releases, present=[NIGHTLY, 'v0.6.0']), 'v0.6.0')
        self.assertEqual(self.pick(listed=[release(NIGHTLY, True)] * 30, present=present), 'v0.6.1')
        self.assertIsNone(self.pick(listed=releases, present=[NIGHTLY]))
        # A plain version that was marked as a prerelease by hand, and an answer on one line.
        withdrawn = [release('v0.6.2', True), *releases]
        self.assertEqual(self.pick(listed=withdrawn, present=[*present, 'v0.6.2'], latest='v0.6.1'), 'v0.6.1')
        self.assertEqual(self.pick(listed=withdrawn, present=['v0.6.2', 'v0.6.0'], indent=None), 'v0.6.0')

    def test_a_named_version_is_taken(self):
        for argument, tag in [('0.5.1665', 'v0.5.1665'), ('v0.5.1665', 'v0.5.1665'), (NIGHTLY, NIGHTLY)]:
            self.assertEqual(self.pick(argument, listed=[release('v0.6.1')], present=[tag, 'v0.6.1']), tag)
        self.assertIsNone(self.pick('0.1.0', listed=[release('v0.6.1')], present=['v0.6.1']))


if __name__ == '__main__':
    unittest.main()
