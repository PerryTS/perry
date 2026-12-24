"""Exercise the actual release workflow shell with read-only API/CLI doubles."""
from datetime import datetime, timedelta, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest
import zipfile

import yaml

from test_release_assets import ReleaseAssetTests

ROOT = Path(__file__).resolve().parents[3]
JOBS = yaml.safe_load((ROOT / '.github/workflows/release-packages.yml').read_text())['jobs']
SHA, BASE = 'a' * 40, 'b' * 40


def step(job, name):
    return next(s['run'] for s in JOBS[job]['steps'] if s.get('name', '').startswith(name))


def shell(script, *args, cwd=ROOT, env=None):
    return subprocess.run(['bash', '-euo', 'pipefail', '-c', script, 'test', *args],
                          cwd=cwd, env={**os.environ, **(env or {})},
                          capture_output=True, text=True, timeout=10)


class ReleasePipeline(unittest.TestCase):
    def test_wasip1_release_does_not_find_a_host_linker(self):
        script = step('build', 'Qualify the release compiler with its packaged wasip1 runtime')
        script = script.replace('${{ matrix.target }}', 'fixture')
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for tool in ('wasm-ld', 'node', 'wasmtime'):
                (root / tool).symlink_to('/bin/bash')
            python = root / 'python'
            python.write_text("""#!/bin/bash
if [[ $1 == scripts/wasi_release_check.py ]]; then
    command -v wasm-ld && exit 42
    [[ ! -d "$WASI_SDK_PATH" ]] || exit 43
    command -v node || exit 44
    [[ -x "$WASMTIME" ]] || exit 45
    echo CHECKED
fi
""")
            python.chmod(0o755)
            result = shell(script, cwd=root, env={
                'RUNNER_OS': 'Linux', 'RUNNER_TEMP': tmp, 'EXPECTED_SHA': SHA,
                'WASMTIME': str(root / 'wasmtime'), 'WASI_SDK_PATH': tmp,
                'PATH': tmp + os.pathsep + os.environ['PATH'],
            })
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertIn('CHECKED', result.stdout)

    def test_windows_ui_is_built_with_the_stdlib(self):
        # Two cargo invocations give the two archives two builds of the runtime,
        # and link.exe rejects them (LNK1227).
        stubs = """
cargo() { echo "CARGO $*"; }
cygpath() { echo true; }
where.exe() { :; }
"""
        for job in ('build', 'build-cross'):
            with self.subTest(job=job):
                built = []
                for s in JOBS[job]['steps']:
                    script = s.get('run', '')
                    if 'build' not in script or not (
                            '-p perry-ui-windows' in script or '-p ${{ matrix.ui_crate }}' in script):
                        continue
                    script = script.replace("${{ runner.os == 'Windows' && 'cargo' || 'mbx' }}", 'cargo')
                    script = script.replace('${{ matrix.ui_crate }}', 'perry-ui-windows')
                    script = re.sub(r'\$\{\{.*?\}\}', 'x86_64-pc-windows-msvc', script)
                    result = shell(stubs + script, env={'RUNNER_OS': 'Windows'})
                    self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                    built += [line for line in result.stdout.splitlines()
                              if line.startswith('CARGO') and 'perry-ui-windows' in line.split()]
                self.assertTrue(built)
                for line in built:
                    self.assertIn('perry-stdlib-static', line.split())

    def test_ui_runtime_check_refuses_two_builds(self):
        def member(build, prefix=''):
            return f'{prefix}perry_runtime-{build * 16}.perry_runtime.{build * 15}-cgu.0.rcgu.o'

        stdlib = member('a', 'perry_stdlib-0123456789abcdef.') + '.rcgu.o'
        for ui, accepted in [(member('a'), True), (member('b'), False), ('app.obj', False)]:
            with self.subTest(ui=ui), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                (root / 'perry_ui_windows.lib').write_text(ui + '\r\n')
                (root / 'perry_stdlib.lib').write_text(stdlib + '\r\n')
                llvm_ar = root / 'llvm-ar'
                llvm_ar.write_text('#!/bin/bash\ncat "$2"\n')
                llvm_ar.chmod(0o755)
                result = shell('scripts/check_ui_runtime_build.sh "$1"', tmp, env={
                    'PATH': tmp + os.pathsep + os.environ['PATH']})
                self.assertEqual(result.returncode == 0, accepted, result.stdout + result.stderr)

    def test_musl_target_flags_stay_out_of_the_host_analyzer_build(self):
        # A crt-static glibc host cannot build the analyzer's proc-macros.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            target = 'x86_64-unknown-linux-musl'
            script = (ROOT / 'scripts/build_linux_musl.sh').read_text().replace('/opt/perry-musl', tmp)
            tools = {
                'uname': 'echo x86_64',
                'getconf': 'echo glibc 2.31',
                'rustup': ':',
                'rustc': f'[ "$1" = -vV ] && echo "host: x86_64-unknown-linux-gnu" || echo {tmp}',
                'mbx': 'echo "target=$RUSTFLAGS" >> "$FLAGS_LOG"',
                'cargo': 'echo "host=${RUSTFLAGS-unset}" >> "$FLAGS_LOG"',
                'file': ':',
                'readelf': ':',
                'llvm-config': 'echo 23.1.8',
            }
            outputs = [f'bin/{tool}' for tool in tools]
            outputs += ['lib/rustlib/x86_64-unknown-linux-gnu/bin/rust-lld', f'out/{target}/prod/perry']
            for name in outputs:
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text('#!/bin/bash\n' + tools.get(path.name, ':') + '\n')
                path.chmod(0o755)
            for library in ('libstdc++.a', 'liblldWasm.a', 'liblldCommon.a'):
                (root / 'lib' / library).write_text('archive')
            log = root / 'flags'
            result = shell(script.replace('${1:?', '${TARGET:?'), env={
                'PATH': f'{tmp}/bin{os.pathsep}{os.environ["PATH"]}', 'CARGO_HOME': tmp,
                'CARGO_TARGET_DIR': f'{tmp}/out', 'LLVM_SYS_231_PREFIX': tmp,
                'PERRY_HOST_LLVM_PREFIX': tmp, 'PERRY_LLD_DIR': tmp, 'PERRY_RELEASE_WASI': '1',
                'PERRY_MUSL_CXX': 'clang++', 'PERRY_MUSL_CXXFLAGS': '-nostdinc++',
                'TARGET': target, 'FLAGS_LOG': str(log),
            })
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            lines = log.read_text().splitlines()
            targets = [line for line in lines if line.startswith('target=')]
            self.assertTrue(targets)
            for line in targets:
                self.assertIn('+crt-static', line)
            self.assertEqual([line for line in lines if line.startswith('host=')], ['host=unset'])

    def test_manifest_version_is_separate_from_download_tag(self):
        source = step('preflight', 'Resolve run mode')
        cases = [
            ('release', '', 'v1.2.3', 'release', 'v1.2.3', '1.2.3'),
            ('workflow_dispatch', '', '', 'stage', '', ''),
            ('workflow_dispatch', 'true', '', 'nightly',
             'nightly-v1.2.3-20261023-r433a1-gaaaaaaaa', '1.2.3-20261023-r433a1-gaaaaaaaa'),
            ('schedule', 'true', '', 'nightly',
             'nightly-v1.2.3-20261023-r433a1-gaaaaaaaa', '1.2.3-20261023-r433a1-gaaaaaaaa'),
        ]
        for sha in [SHA, '01234567' + 'a' * 32]:
            for event, nightly, release_tag, mode, tag, version in cases:
                with self.subTest(event=event, nightly=nightly, sha=sha), tempfile.TemporaryDirectory() as tmp:
                    root = Path(tmp)
                    (root / 'Cargo.toml').write_text('[workspace.package]\nversion = "1.2.3"\n')
                    output = root / 'output'
                    result = shell('date() { echo 20261023; }\n' + source, cwd=root, env={
                        'EVENT': event, 'NIGHTLY': nightly, 'RELEASE_TAG': release_tag,
                        'CUT_RELEASE': '', 'EXISTING_TAG': '', 'CANDIDATE_SHA': sha,
                        'ASSETS_FROM_RUN': '', 'PUBLISH_NPM': '',
                        'SHA': sha, 'REF': 'refs/heads/main', 'REF_NAME': 'main',
                        'RUN_NUMBER': '433', 'RUN_ATTEMPT': '1', 'GITHUB_OUTPUT': str(output),
                    })
                    self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                    values = dict(line.split('=', 1) for line in output.read_text().splitlines())
                    self.assertEqual((values['mode'], values['tag'], values['version']),
                                     (mode, tag.replace('aaaaaaaa', sha[:8]), version.replace('aaaaaaaa', sha[:8])))
                    self.assertEqual(values['checkout-sha'], sha)

        # Both shells consume the resolved semver, while the artifact URL keeps
        # the tag. In particular, neither reconstructs a version from that URL.
        for name, argument in [('Unix', '"$RELEASE_VERSION"'),
                               ('Windows', '$env:RELEASE_VERSION')]:
            signing = next(s for s in JOBS['build']['steps']
                           if s.get('name') == f'Sign authenticated CLI update manifest ({name})')
            self.assertEqual(signing['env']['RELEASE_VERSION'], '${{ needs.preflight.outputs.version }}')
            self.assertIn('--release-version ' + argument, signing['run'])

    def test_asset_recovery_preflight_requires_a_completed_tag_run(self):
        source = step('preflight', 'Resolve run mode')
        stub = r'''
 git() {
   case "$1" in
     fetch) : ;;
     show) echo 'version = "1.2.3"' ;;
     rev-parse) echo "$SHA" ;;
     *) return 99 ;;
   esac
 }
 gh() {
   case "$*" in
     'release view '*) : ;;
     *'/artifacts'*) printf '101\n102\n' ;;
     *'/actions/runs/'*) echo "$SOURCE_RUN" ;;
     *) return 99 ;;
   esac
 }
'''
        good = dict(status='completed', head_sha=SHA, path='.github/workflows/release-packages.yml')
        cases = [({}, good, True), ({'ASSETS_FROM_RUN': 'not-a-run'}, good, False),
                 ({'EXISTING_TAG': ''}, good, False), ({'PUBLISH_NPM': 'true'}, good, False),
                 ({'CUT_RELEASE': 'true'}, good, False), ({'NIGHTLY': 'true'}, good, False),
                 ({}, {**good, 'head_sha': BASE}, False),
                 ({}, {**good, 'status': 'in_progress'}, False),
                 ({}, {**good, 'path': '.github/workflows/test.yml'}, False)]
        for changes, run, success in cases:
            with self.subTest(changes=changes, run=run), tempfile.TemporaryDirectory() as tmp:
                output = Path(tmp) / 'output'
                result = shell(stub + source, cwd=tmp, env={
                    'EVENT': 'workflow_dispatch', 'NIGHTLY': '', 'RELEASE_TAG': '',
                    'CUT_RELEASE': '', 'EXISTING_TAG': 'v1.2.3', 'CANDIDATE_SHA': SHA,
                    'ASSETS_FROM_RUN': '42', 'PUBLISH_NPM': '', 'SOURCE_RUN': json.dumps(run),
                    'SHA': SHA, 'REF': 'refs/heads/release/recovery', 'REF_NAME': 'release/recovery',
                    'RUN_NUMBER': '433', 'RUN_ATTEMPT': '1', 'GITHUB_OUTPUT': str(output),
                    'REPO': 'test/repo', **changes,
                })
                self.assertEqual(result.returncode == 0, success, result.stdout + result.stderr)
                if success:
                    values = dict(line.split('=', 1) for line in output.read_text().splitlines())
                    self.assertEqual(values['mode'], 'republish')
                    self.assertEqual(values['assets-run'], '42')
                    self.assertEqual(json.loads(values['npm-artifact-ids']), [101, 102])

    def test_ancestor_comparison_is_complete_and_safe(self):
        source = step('await-tests', 'Wait for Tests')
        function = source[source.index('  plumbing_only() {'):source.index('  if gate_green "$SHA";')]
        good = dict(status='ahead', behind_by=0, base_commit={'sha': BASE},
                    merge_base_commit={'sha': BASE},
                    files=[dict(filename='changelog.d/fix.md', status='added')])
        cases = [('good', good, True)]
        for path in ['crates/runtime.rs', '.github/workflows/test.yml', 'Cargo.toml',
                     'changelog.d/../crates/unsafe.rs', 'changelog.d//x',
                     'changelog.d/x\ny', 'scripts/linux-x/y.Dockerfile']:
            cases.append((path, {**good, 'files': [dict(filename=path, status='modified')]}, False))
        for path in ['scripts/linux-glibc-2.31.Dockerfile', '.github/workflows/release-packages.yml']:
            cases.append((path, {**good, 'files': [dict(filename=path, status='modified')]}, True))
        for count in [0, 299, 300, 301]:
            cases.append((str(count), {**good, 'files': good['files'] * count}, 0 < count < 300))
        for old, allowed in [('crates/runtime.rs', False), ('changelog.d/old.md', True), (None, False)]:
            cases.append(('rename ' + str(old), {**good, 'files': [dict(
                filename='changelog.d/new.md', status='renamed', previous_filename=old)]}, allowed))
        for patch in [dict(status='diverged'), dict(behind_by=1), dict(files=None),
                      dict(base_commit={'sha': SHA}), dict(merge_base_commit={'sha': SHA}),
                      dict(files=[dict(filename='changelog.d/x', status='unknown')])]:
            cases.append((str(patch), {**good, **patch}, False))
        for name, data, expected in cases:
            with self.subTest(name=name):
                result = shell(function + '\nplumbing_only "$1" "$2"', json.dumps(data), BASE)
                self.assertEqual(result.returncode == 0, expected, result.stderr)
        self.assertNotEqual(shell(function + '\nplumbing_only "$1" "$2"', '{bad', BASE).returncode, 0)

    def test_tag_lookup_fails_closed(self):
        source = step('create-release', 'Create tag')
        fragment = source[source.index('existing=""'):source.index('./scripts/cut_release_notes.sh')]
        stub = 'gh() { printf "%s\\n" "$RESPONSE"; return "$RC"; }\n'
        cases = [(0, 'HTTP/2.0 200 OK\n\n' + SHA, 0, '1'),
                 (0, 'HTTP/2.0 200 OK\n\n' + BASE, 1, None),
                 (0, 'HTTP/2.0 200 OK\n\n12345678garbage', 1, None),
                 (0, 'HTTP/2.0 200 OK\n\n', 1, None),
                 (1, 'HTTP/2.0 404 Not Found\n\n{"message":"Not Found"}', 0, '0'),
                 (1, 'HTTP/2.0 403 Forbidden', 1, None),
                 (1, 'HTTP/2.0 500 Server Error', 1, None),
                 (1, 'network failure', 1, None)]
        for rc, response, expected, reuse in cases:
            with self.subTest(response=response):
                result = shell(stub + fragment + '\necho "REUSE=$reuse_tag"', env={
                    'RC': str(rc), 'RESPONSE': response, 'SHA': SHA, 'TAG': 'v0.0.1', 'REPO': 'test/repo'})
                self.assertEqual(result.returncode, expected, result.stderr)
                if reuse is not None:
                    self.assertIn('REUSE=' + reuse, result.stdout)

    def test_ancestor_test_gate_keeps_simulator_on_candidate(self):
        source = step('await-tests', 'Wait for Tests')
        with tempfile.TemporaryDirectory() as tmp:
            log = Path(tmp) / 'calls'
            stub = r'''
gh() {
  printf '%s\n' "$*" >> "$CALLS"
  case "$*" in
    *'/commits?'*) printf '%s\n%s\n' "$SHA" "$BASE" ;;
    *'/compare/'*) printf '{"status":"ahead","behind_by":0,"base_commit":{"sha":"%s"},"merge_base_commit":{"sha":"%s"},"files":[{"filename":"changelog.d/fix.md","status":"added"}]}' "$BASE" "$BASE" ;;
    *'/jobs?'*) echo '{"jobs":[{"name":"full-suite-gate","conclusion":"success"}]}' ;;
    *'/git/ref/heads/'*) echo "$SHA" ;;
    'workflow run compiler-runtime.yml'*) echo dispatched ;;
    *'compiler-runtime.yml/runs?'*)
      n=$(cat "$CALLS.sim" 2>/dev/null || echo 0); echo $((n + 1)) > "$CALLS.sim"
      if [ "$n" = 0 ]; then echo '{"workflow_runs":[]}'
      else echo '{"workflow_runs":[{"id":77,"head_sha":"'"$SHA"'","status":"completed","conclusion":"success","html_url":"sim-success"}]}'; fi ;;
    *"head_sha=$BASE"*) echo '{"workflow_runs":[{"id":42,"head_sha":"'"$BASE"'","status":"completed","conclusion":"success","html_url":"test-success"}]}' ;;
    *"head_sha=$SHA"*) echo '{"workflow_runs":[]}' ;;
    *) echo "unexpected gh call: $*" >&2; return 1 ;;
  esac
}
sleep() { echo 'unexpected wait' >&2; exit 99; }
'''
            # release_gate_runs.py pages the run's jobs through the `gh` binary,
            # which a shell function cannot stand in for.
            bin_dir = Path(tmp) / 'bin'
            bin_dir.mkdir()
            fake_gh = bin_dir / 'gh'
            fake_gh.write_text('#!/bin/sh\necho "$*" >> "$CALLS"\n'
                               'echo \'{"jobs":[{"name":"simctl-tests / simctl","status":"completed","conclusion":"success"}]}\'\n')
            fake_gh.chmod(0o755)
            result = shell(stub + source, env={'CALLS': str(log), 'SHA': SHA, 'BASE': BASE,
                'MODE': 'cut-release', 'REF_NAME': 'release/test', 'REPO': 'test/repo',
                'PATH': str(bin_dir) + os.pathsep + os.environ['PATH']})
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            calls = log.read_text()
            self.assertIn('workflow run compiler-runtime.yml', calls)
            self.assertIn('suite=simctl-tests', calls)
            self.assertNotIn('workflow run test.yml', calls)
            sim_queries = [c for c in calls.splitlines() if 'compiler-runtime.yml/runs?' in c]
            self.assertEqual(len(sim_queries), 2)
            self.assertTrue(all('head_sha=' + SHA in c for c in sim_queries), calls)

    def test_tarball_set_matches_names_not_just_count(self):
        source = step('npm-publish', 'Bundle exact npm')
        for names, expected in [(['perryts-perry-a-1.tgz', 'perryts-perry-1.tgz'], 0),
                                ([], 1),
                                (['perryts-perry-a-1.tgz'], 1),
                                (['perryts-perry-a-1.tgz', 'wrong-1.tgz'], 1),
                                (['perryts-perry-a-1.tgz', 'perryts-perry-1.tgz', 'extra.tgz'], 1)]:
            with self.subTest(names=names), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                package = root / 'npm' / 'fixture'
                package.mkdir(parents=True)
                for name in names:
                    (package / name).touch()
                (root / 'npm-publish-manifest.json').write_text(json.dumps({'packages': [
                    {'name': '@perryts/perry-a', 'version': '1'}, {'name': '@perryts/perry', 'version': '1'}]}))
                (root / 'socket-scan-receipt.json').write_text('{}')
                result = shell(source, cwd=root)
                self.assertEqual(result.returncode, expected, result.stdout + result.stderr)
                if expected:
                    self.assertIn('  on disk:', result.stderr)
                    self.assertNotIn('unbound variable', result.stderr)
                    for name in names:
                        self.assertIn('npm/fixture/' + name, result.stderr)

    def test_wrapper_is_withheld_when_visibility_fails(self):
        source = step('npm-publish', 'npm publish exact')
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'npm-publish-manifest.json').write_text(json.dumps({'packages': [
                {'name': '@perryts/perry-a', 'version': '1', 'path': 'platform.tgz', 'sha1': SHA},
                {'name': '@perryts/perry', 'version': '1', 'path': 'wrapper.tgz', 'sha1': SHA}]}))
            stub = r'''
node() {
  if [ "$1" = scripts/publish/platform-visibility.mjs ]; then return 1; fi
  command node "$@"
}
npm() { printf '%s\n' "$*" >> "$CALLS"; }
'''
            result = shell(stub + source, cwd=root, env={'CALLS': str(root / 'calls'),
                'NPM_TOKEN': '', 'NODE_AUTH_TOKEN': '', 'NPM_AUTH_TOKEN': '', 'DIST_TAG': 'test'})
            self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
            calls = (root / 'calls').read_text()
            self.assertIn('publish ./platform.tgz', calls)
            self.assertNotIn('publish ./wrapper.tgz', calls)

    def test_intel_llvm_kegs_are_kept_whole_and_relinked(self):
        action = yaml.safe_load((ROOT / '.github/actions/setup-llvm23/action.yml').read_text())
        steps = {s['name'].removesuffix(' (macOS x86_64)'): s for s in action['runs']['steps']}
        names = list(steps)
        make_name, adopt, pack = (steps[n]['run'] for n in (
            'LLVM 23 keg name', 'Adopt LLVM 23 kegs', 'Pack LLVM 23 kegs'))
        install = steps['LLVM 23 (macOS, brew)']
        # The save follows the install and the pack, before anything else can fail.
        first = names.index('LLVM 23 (macOS, brew)')
        self.assertEqual(names[first + 1:first + 3], ['Pack LLVM 23 kegs', 'Save LLVM 23 kegs'])
        self.assertEqual(steps['Save LLVM 23 kegs']['if'],
                         "steps.llvm-kegs-pack.outputs.packed == 'true'")
        guard = steps['Pack LLVM 23 kegs']['if']
        self.assertIn("&& github.ref == 'refs/heads/main'", guard)
        self.assertIn('&& contains(fromJSON(\'["schedule", "push", "workflow_dispatch"]\'), '
                      'github.event_name)', guard)
        # The formulae and the name come from one homebrew-core commit, on Intel only.
        self.assertRegex(action['inputs']['homebrew-core']['default'], r'^[0-9a-f]{40}$')
        self.assertEqual(steps['LLVM 23 keg name']['env']['CORE_PIN'], '${{ inputs.homebrew-core }}')
        self.assertEqual(install['env']['CORE_PIN'],
                         "${{ runner.arch == 'X64' && inputs.homebrew-core || '' }}")
        name = '${{ steps.llvm-kegs.outputs.name }}'
        download, save = steps['Download LLVM 23 kegs'], steps['Save LLVM 23 kegs']
        self.assertEqual((download['env']['KEGS'], save['with']['name']), (name, name))
        self.assertIs(download['continue-on-error'], True)
        self.assertEqual(steps['Adopt LLVM 23 kegs']['if'],
                         "steps.llvm-kegs-download.outputs.downloaded == 'true'")
        self.assertTrue(save['uses'].endswith('/upload-artifact'))
        self.assertEqual(save['with']['path'], '${{ runner.temp }}/llvm23-kegs.tar')
        self.assertEqual((save['with']['retention-days'], save['with']['overwrite']), (90, True))
        for job in ('prime-macos-x86_64-cache', 'build'):
            self.assertEqual(JOBS[job]['permissions'], {'contents': 'read', 'actions': 'read'})
        # The kegs are an artifact of the release run, and no release asset.
        for job in JOBS.values():
            for used in job.get('steps', ()):
                if used.get('uses', '').endswith('/download-artifact') and 'name' not in used['with']:
                    self.assertRegex(used['with']['pattern'], r'^(!llvm23-kegs-\*|(?!llvm|\*).+)$')
        # Unusable kegs do not fail the job: the install runs unless they were adopted.
        self.assertIs(steps['Adopt LLVM 23 kegs']['continue-on-error'], True)
        self.assertEqual(install['env']['KEGS_PREFIX'],
                         '${{ steps.llvm-kegs-adopt.outputs.prefix }}')
        self.assertTrue(guard.startswith(
            "(steps.llvm-install.outputs.pinned == 'true' || (steps.llvm-kegs-adopt.outputs.prefix"
            " != '' && steps.llvm-kegs-download.outputs.old == 'true')) && "), guard)
        # Like brew: unlink acts on the keg opt/ names, and link refuses while
        # another version is linked.
        brew = r'''#!/bin/bash
name="${!#}"
case "$1" in
  --prefix) echo "$PREFIX" ;;
  unlink) [[ $(readlink "$PREFIX/opt/$name") == "../Cellar/$(cat "$PREFIX/linked/$name")" ]] \
    && rm "$PREFIX/linked/$name"; exit 0 ;;
  link) [[ ! -e $PREFIX/linked/$name ]] || { echo "already linked: $name" >&2; exit 1; }
    [[ $name != llvm ]] || { echo 'llvm is keg-only' >&2; exit 1; }
    readlink "$PREFIX/opt/$name" | sed 's,^../Cellar/,,' > "$PREFIX/linked/$name" ;;
  *) echo "unexpected brew $*" >&2; exit 99 ;;
esac
'''
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'bin').mkdir()
            for tool, source in (('brew', brew), ('sw_vers', '#!/bin/bash\necho 26.2\n')):
                (root / 'bin' / tool).write_text(source)
                (root / 'bin' / tool).chmod(0o755)
            env = {'PATH': f"{root / 'bin'}{os.pathsep}{os.environ['PATH']}", 'RUNNER_TEMP': tmp,
                   'ADOPTED': '', 'OLD': 'false',
                   'RUNNER_OS': 'macOS', 'RUNNER_ARCH': 'X64', 'GITHUB_OUTPUT': str(root / 'out')}

            def run(source, prefix, **extra):
                return shell(source, cwd=root, env={**env, 'PREFIX': str(root / prefix), **extra})

            def name_of(pin):
                (root / 'out').write_text('')
                self.assertEqual(run(make_name, 'old', CORE_PIN=pin).returncode, 0)
                return (root / 'out').read_text()

            self.assertEqual(name_of(SHA), f'name=llvm23-kegs-macOS-X64-26-{SHA}\n')

            kegs, tar = ['llvm/23.1.8', 'zstd/1.6.0_1'], root / 'llvm23-kegs.tar'
            (root / 'old/opt').mkdir(parents=True)
            head = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=ROOT, text=True).strip()

            def packed(sha=head):
                (root / 'out').write_text('')
                result = shell(pack, env={
                    **env, 'PREFIX': str(root / 'old'), 'GITHUB_SHA': sha,
                    'LLVM_SYS_231_PREFIX': str(root / 'old/opt/llvm')})
                self.assertEqual('packed=true' in (root / 'out').read_text(), tar.exists())
                return result.returncode == 0, tar.exists()

            receipt = json.dumps({'runtime_dependencies': [{'full_name': 'zstd'}]})
            for keg in kegs:
                self.assertEqual(packed(), (False, False), 'an incomplete install must not be packed')
                (root / 'old/Cellar' / keg / 'bin').mkdir(parents=True)
                (root / 'old/opt' / keg.split('/')[0]).symlink_to(f'../Cellar/{keg}')
                self.assertEqual(packed(), (False, False), 'a keg without its receipt is incomplete')
                (root / 'old/Cellar' / keg / 'INSTALL_RECEIPT.json').write_text(receipt)
            tools = root / 'old/Cellar/llvm/23.1.8/bin'
            for tool in ('llvm-config', 'opt', 'clang'):
                (tools / tool).write_text('#!/bin/bash\necho 23.1.8\n')
                (tools / tool).chmod(0o755)
            # A release rebuilt from a tag runs on main with another commit checked out.
            self.assertEqual(packed(SHA), (True, False))
            self.assertEqual(packed(), (True, True))
            good = tar.read_bytes()
            (tools / 'opt').write_text('#!/bin/bash\necho "Library not loaded" >&2; exit 134\n')
            self.assertEqual(packed(), (True, True))
            broken = tar.read_bytes()

            def tree(prefix):
                return {str(p.relative_to(prefix)): p.is_symlink() and os.readlink(p)
                        or p.is_file() and p.read_text() for p in prefix.rglob('*')}

            for name, archive, usable in (('good', good, True), ('again', good, True),
                                          ('broken', broken, False),
                                          ('cut', good[:len(good) // 4], False)):
                with self.subTest(archive=name):
                    new = root / name
                    for directory in ('opt', 'linked', 'Cellar/zstd/1.5.0'):
                        (new / directory).mkdir(parents=True)
                    (new / 'opt/zstd').symlink_to('../Cellar/zstd/1.5.0')
                    (new / 'linked/zstd').write_text('zstd/1.5.0\n')
                    before = tree(new)
                    tar.write_bytes(archive)
                    (root / 'out').write_text('')
                    old = 'true' if name != 'good' else 'false'
                    result = run(adopt, name, OLD=old)
                    self.assertEqual(result.returncode == 0, usable, result.stdout + result.stderr)
                    self.assertEqual((root / 'out').read_text(),
                                     f'prefix={new}/opt/llvm\n' if usable else '')
                    self.assertFalse((root / 'llvm23-kegs').exists())
                    self.assertEqual(tar.exists(), name == 'again')
                    if not usable:
                        self.assertEqual(tree(new), before, 'the image must be left as it was')
                        continue
                    for keg in kegs:
                        linked = new / 'opt' / keg.split('/')[0]
                        self.assertEqual(linked.resolve(), (new / 'Cellar' / keg).resolve())
                    self.assertEqual((new / 'linked/zstd').read_text().strip(), 'zstd/1.6.0_1')
                    if name == 'again':
                        # The downloaded archive itself is saved again.
                        (root / 'out').write_text('')
                        self.assertEqual(shell(pack, env={
                            **env, 'GITHUB_SHA': head, 'ADOPTED': 'x'}).returncode, 0)
                        self.assertEqual((root / 'out').read_text(), 'packed=true\n')
                        self.assertEqual(tar.read_bytes(), good)

    def test_intel_llvm_kegs_come_only_from_a_release_run_of_main(self):
        action = yaml.safe_load((ROOT / '.github/actions/setup-llvm23/action.yml').read_text())
        download = next(s['run'] for s in action['runs']['steps']
                        if s['name'].startswith('Download LLVM 23 kegs'))
        gh = r'''#!/bin/bash
[ "$1" = api ] || exit 99
file="$REPLIES/$(tr '/?=&' '____' <<< "${2#repos/o/r/}")"
[ -f "$file" ] || { echo "HTTP 404 $2" >&2; exit 1; }
cat "$file"
'''
        release = '.github/workflows/release-packages.yml'
        good = {'event': 'schedule', 'path': release, 'status': 'behind'}
        # The newest artifact first: what differs from a good one -> is it taken?
        cases = (
            ('behind main', {}, True), ('head of main', {'status': 'identical'}, True),
            ('dispatched', {'event': 'workflow_dispatch'}, True), ('old', {'age': 31}, True),
            ('pull request', {'event': 'pull_request'}, False),
            ('fork', {'head_repository_id': 2}, False),
            ('other workflow', {'path': '.github/workflows/test.yml'}, False),
            ('branch', {'status': 'ahead'}, False), ('diverged', {'status': 'diverged'}, False),
            ('expired', {'expired': True}, False), ('run is gone', {'event': None}, False),
            ('other bytes', {'digest': 'sha256:' + '0' * 64}, False))
        for name, change, taken in cases:
            with self.subTest(case=name), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                for directory in ('bin', 'replies'):
                    (root / directory).mkdir()
                for tool, source in (('gh', gh), ('sleep', '#!/bin/bash\n')):
                    (root / 'bin' / tool).write_text(source)
                    (root / 'bin' / tool).chmod(0o755)
                artifacts = []
                # Artifact 1 is an older good one, 2 is the case.
                for number, spec in ((1, good), (2, {**good, **change})):
                    def reply(path, value):
                        (root / 'replies' / path).write_text(json.dumps(value))
                    with zipfile.ZipFile(root / f'replies/actions_artifacts_{number}_zip', 'w') as z:
                        z.writestr('llvm23-kegs.tar', f'kegs {number}')
                    data = (root / f'replies/actions_artifacts_{number}_zip').read_bytes()
                    sha = str(number) * 40
                    made = (datetime.now(timezone.utc)
                            - timedelta(days=spec.get('age', 40 if number == 1 else 1)))
                    artifacts.append({
                        'id': number, 'expired': spec.get('expired', False),
                        'digest': spec.get('digest', f'sha256:{hashlib.sha256(data).hexdigest()}'),
                        'created_at': made.strftime('%Y-%m-%dT%H:%M:%SZ'),
                        'workflow_run': {'id': number, 'head_sha': sha, 'repository_id': 1,
                                         'head_repository_id': spec.get('head_repository_id', 1)}})
                    if spec['event']:
                        reply(f'actions_runs_{number}', {'event': spec['event'], 'path': spec['path']})
                    reply(f'compare_refs_heads_main...{sha}', {'status': spec['status']})
                reply('actions_artifacts_name_kegs_per_page_100', {'artifacts': artifacts})
                (root / 'out').write_text('')
                result = shell(download, cwd=root, env={
                    'PATH': f"{root / 'bin'}{os.pathsep}{os.environ['PATH']}",
                    'REPLIES': str(root / 'replies'), 'RUNNER_TEMP': tmp, 'KEGS': 'kegs',
                    'GITHUB_REPOSITORY': 'o/r', 'GITHUB_OUTPUT': str(root / 'out')})
                tar, out = root / 'llvm23-kegs.tar', (root / 'out').read_text()
                self.assertFalse((root / 'llvm23-kegs.reply').exists())
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertEqual(tar.read_text(), 'kegs 2' if taken else 'kegs 1')
                old = 'true' if not taken or name == 'old' else 'false'
                self.assertEqual(out, f'downloaded=true\nold={old}\n')

    def test_intel_llvm_is_installed_from_the_pinned_formulae(self):
        action = yaml.safe_load((ROOT / '.github/actions/setup-llvm23/action.yml').read_text())
        install = next(s['run'] for s in action['runs']['steps']
                       if s['name'] == 'LLVM 23 (macOS, brew)')
        # Like brew: formulae come from the homebrew-core checkout only without
        # the API. `deps` fails where brew cannot load the pinned formulae.
        brew = r'''#!/bin/bash
from=api; [[ -z $HOMEBREW_NO_INSTALL_FROM_API ]] || from="$(cat "$CORE/llvm.rb")"
echo "$* from=$from auto_update=${HOMEBREW_NO_AUTO_UPDATE:-yes}" >> "$CALLS"
case "$1" in
  --repository) echo "$CORE" ;;
  --prefix) echo "$BREW_LLVM" ;;
  deps) exit "$DEPS_RC" ;;
  install) ;;
  *) echo "unexpected brew $*" >&2; exit 99 ;;
esac
'''
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for directory in ('bin', 'llvm/bin', 'remote'):
                (root / directory).mkdir(parents=True)
            for path, source in (('bin/brew', brew), ('bin/sleep', '#!/bin/bash\n'),
                                 ('llvm/bin/llvm-config', '#!/bin/bash\necho 23.1.8\n')):
                (root / path).write_text(source)
                (root / path).chmod(0o755)

            def git(*args):
                return subprocess.check_output(
                    ['git', '-c', 'user.name=t', '-c', 'user.email=t@example.invalid',
                     '-c', 'commit.gpgsign=false', '-C', str(root / 'remote'), *args], text=True).strip()

            git('init', '-q')
            (root / 'remote/llvm.rb').write_text('pin')
            git('add', '.')
            git('commit', '-qm', 'pin')
            pin = git('rev-parse', 'HEAD')
            (root / 'remote/llvm.rb').write_text('later')
            git('commit', '-qam', 'later')
            git('config', 'uploadpack.allowAnySHA1InWant', 'true')
            # name, pin, adopted prefix, can brew load the pin -> install line, output
            pinned, latest = 'from=pin auto_update=1', 'from=api auto_update=yes'
            for name, sha, prefix, deps_rc, line, output in (
                    ('pinned', pin, '', 0, pinned, 'pinned=true\n'),
                    ('unfetchable', SHA, '', 0, latest, 'pinned=false\n'),
                    ('unloadable', pin, '', 1, latest, 'pinned=false\n'),
                    ('arm64', '', '', 0, latest, 'pinned=false\n'),
                    ('adopted', pin, str(root / 'llvm'), 0, None, '')):
                with self.subTest(case=name):
                    for file in ('calls', 'out', 'env'):
                        (root / file).write_text('')
                    (root / 'core').mkdir()
                    (root / 'core/llvm.rb').write_text("the image's")
                    result = shell(install, cwd=root, env={
                        'PATH': f"{root / 'bin'}{os.pathsep}{os.environ['PATH']}",
                        'CORE': str(root / 'core'), 'CALLS': str(root / 'calls'),
                        'BREW_LLVM': str(root / 'llvm'), 'DEPS_RC': str(deps_rc),
                        'KEGS_PREFIX': prefix, 'CORE_PIN': sha,
                        'GITHUB_OUTPUT': str(root / 'out'), 'GITHUB_ENV': str(root / 'env'),
                        'GIT_CONFIG_COUNT': '1', 'GIT_CONFIG_VALUE_0':
                            'https://github.com/Homebrew/homebrew-core',
                        'GIT_CONFIG_KEY_0': f"url.{root / 'remote'}.insteadOf"})
                    self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                    installs = [c for c in (root / 'calls').read_text().splitlines()
                                if c.startswith('install')]
                    self.assertEqual(installs, [f'install llvm@23 {line}'] if line else [])
                    self.assertEqual((root / 'out').read_text(), output)
                    self.assertEqual((root / 'env').read_text(),
                                     f"LLVM_SYS_231_PREFIX={root / 'llvm'}\n")
                    # No checkout of ours stays behind for a later `brew update`.
                    if name in ('arm64', 'adopted'):
                        shutil.rmtree(root / 'core')
                    self.assertFalse((root / 'core').exists())

    def test_apt_install_still_gates_after_update_failure(self):
        workflows = [JOBS, yaml.safe_load((ROOT / '.github/workflows/test.yml').read_text())['jobs']]
        sources = [s['run'] for jobs in workflows for job in jobs.values()
                   for s in job.get('steps', [])
                   if 'sudo apt-get update' in s.get('run', '') and '_bad=' in s['run']]
        action = yaml.safe_load((ROOT / '.github/actions/setup-llvm23/action.yml').read_text())
        sources += [s['run'] for s in action['runs']['steps']
                    if 'sudo apt-get update' in s.get('run', '')]
        self.assertEqual(len(sources), 9, 'exercise every changed apt site')
        for source in sources:
            start = source.index('if _bad=')
            lines = source[start:].splitlines()
            cached = 'install_online() {' in source
            if cached:
                end = lines.index(
                    'if [ "$mirror_ok" -ne 1 ]; then install_offline; fi'
                )
            else:
                end = next(i for i, line in enumerate(lines)
                           if 'apt-get install' in line and 'sudo' in line)
                while lines[end].rstrip().endswith('\\'):
                    end += 1
            fragment = '\n'.join(lines[:end + 1])
            # online rc, offline rc, populated cache, expected final rc
            cases = [(0, 0, False, 0), (42, 42, cached, 42)]
            if cached:
                cases += [(42, 0, True, 0), (42, 0, False, 1)]
            for install_rc, offline_rc, warm, expected in cases:
                with self.subTest(case=(cached, install_rc, offline_rc, warm)), tempfile.TemporaryDirectory() as tmp:
                    cache = Path(tmp) / 'debs'
                    cache.mkdir()
                    if cached and warm:
                        for pkg in ('llvm-23-dev', 'llvm-23-tools',
                                    'libpolly-23-dev', 'clang-23',
                                    'liblld-23', 'liblld-23-dev'):
                            (cache / f'{pkg}_fixture.deb').touch()
                    stub = r'''
sudo() {
  case "$*" in
    'grep '*) return 1 ;;
    'apt-get update'*) return 100 ;;
    *'apt-get install'*'.deb'*)
      echo OFFLINE_REACHED; return "$OFFLINE_RC" ;;
    *'apt-get install'*) echo INSTALL_REACHED; return "$INSTALL_RC" ;;
    *) echo "unexpected sudo: $*" >&2; return 99 ;;
  esac
}
apt-cache() { echo 'Candidate: 23.1.7'; }
getent() { return 1; }
sleep() { :; }
'''
                    result = shell(stub + fragment, cwd=Path(tmp), env={
                        'INSTALL_RC': str(install_rc),
                        'OFFLINE_RC': str(offline_rc),
                        'LLVM_DEBS': str(cache),
                        'LLVM_DEBS_EXACT_HIT': 'true',
                        'TMPDIR': tmp,
                    })
                    self.assertEqual(result.returncode, expected,
                                     result.stdout + result.stderr)
                    self.assertIn('INSTALL_REACHED', result.stdout)
                    self.assertEqual(
                        'OFFLINE_REACHED' in result.stdout,
                        cached and warm and install_rc != 0,
                    )
                    if cached and install_rc and not warm:
                        self.assertIn('cache is cold', result.stdout)

    def test_release_notes_cap_preserves_unicode_and_bounds(self):
        source = step('create-release', 'Create tag')
        fragment = source[source.index('LIMIT='):source.index('# Created with GITHUB_TOKEN:')]
        for body in ['short notes\n', 'Unicode: 日本語\n' * 100000, 'x' * 150000 + '\n']:
            with self.subTest(size=len(body)), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                (root / 'changelog.d').mkdir()
                (root / 'release-notes-full.md').write_text(body)
                result = shell(fragment.replace('/tmp/', tmp + '/'), cwd=root,
                               env={'TAG': 'v0.0.1', 'REPO': 'test/repo',
                                    # The fragment starts at LIMIT=; the workflow sets
                                    # notes_dir just before it (release_notes_source.sh).
                                    'notes_dir': 'changelog.d'})
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                actual = (root / 'release-notes.md').read_text()
                self.assertLess(len(actual.encode()), 125000)
                if len(body.encode()) > 120000:
                    self.assertIn('These notes are truncated.', actual)
                else:
                    self.assertEqual(actual, body)


if __name__ == '__main__':
    unittest.main()
