"""Exercise the actual release workflow shell with read-only API/CLI doubles."""
from datetime import datetime, timedelta, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile
import unittest
import zipfile

import yaml

from test_release_assets import ReleaseAssetTests

ROOT = Path(__file__).resolve().parents[3]
JOBS = yaml.safe_load((ROOT / '.github/workflows/release-packages.yml').read_text())['jobs']
LLVM_STEPS = yaml.safe_load(
    (ROOT / '.github/actions/setup-llvm23/action.yml').read_text())['runs']['steps']
SHA, BASE = 'a' * 40, 'b' * 40


def step(job, name):
    return next(s['run'] for s in JOBS[job]['steps'] if s.get('name', '').startswith(name))


def llvm_step(name):
    return next(s['run'] for s in LLVM_STEPS if s['name'].startswith(name))


def shell(script, *args, cwd=ROOT, env=None, timeout=10):
    return subprocess.run(['bash', '-euo', 'pipefail', '-c', script, 'test', *args],
                          cwd=cwd, env={**os.environ, **(env or {})},
                          capture_output=True, text=True, timeout=timeout)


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
if [[ $1 == scripts/wasi/wasi_release_check.py ]]; then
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
                result = shell('scripts/release/check_ui_runtime_build.sh "$1"', tmp, env={
                    'PATH': tmp + os.pathsep + os.environ['PATH']})
                self.assertEqual(result.returncode == 0, accepted, result.stdout + result.stderr)

    def test_shipped_stdlib_is_built_with_the_runtime(self):
        # Cargo picks the features of perry-runtime per invocation
        # (scripts/release/check_stdlib_runtime_build.sh). The host's first step builds
        # the two apart; the one-graph step after it writes the shipped archives.
        lines = [line.strip() for job in ('build', 'build-cross') for s in JOBS[job]['steps']
                 if s.get('name') != 'Build runtime libraries'
                 for line in s.get('run', '').splitlines() if '-p perry-stdlib-static' in line]
        self.assertGreaterEqual(len(lines), 6)
        self.assertEqual([line for line in lines if '-p perry-runtime-static' not in line], [])

    def test_cross_archives_are_checked_against_the_runtime(self):
        check = './scripts/release/check_stdlib_runtime_build.sh '
        for job, name, calls in [
                ('build', 'Build iOS cross-compile libraries', ['"target/$triple/prod"']),
                ('build', 'Package the Apple cross bundles', ['"target/${{ matrix.target }}/prod"']),
                ('build', 'Write GC effects sidecars', ['"$android"', '"$android" libperry_ui_android.a']),
                ('build-cross', 'Build runtime + stdlib + UI',
                 ['"target/${{ matrix.target }}/prod"',
                  '"target/${{ matrix.target }}/prod" "${{ matrix.ui_lib }}"'])]:
            with self.subTest(job=job, name=name):
                self.assertEqual([line.split(check)[1].removesuffix(' ;;')
                                  for line in step(job, name).splitlines() if check in line], calls)

    def test_one_macos_arm64_job_makes_every_apple_bundle(self):
        # GitHub cancels a job that gets no macOS arm64 machine, and each such
        # job is one more that a release can lose.
        rows = [(job, row) for job in ('build', 'build-cross')
                for row in JOBS[job]['strategy']['matrix']['include']]
        arm64 = [name for name, job in JOBS.items() if job.get('runs-on') == 'macos-15']
        arm64 += [(job, row['target']) for job, row in rows if row['os'] == 'macos-15']
        self.assertEqual(arm64, [('build', 'aarch64-apple-darwin')])

        bundles = []
        for job, row in rows:
            for s in JOBS[job]['steps']:
                name = s.get('with', {}).get('name', '')
                if not name.startswith('perry-cross-') or 'upload-artifact' not in s['uses']:
                    continue
                if {"runner.os == 'macOS'": not row['os'].startswith('macos'),
                        "matrix.target == 'aarch64-apple-darwin'": row['target'] != 'aarch64-apple-darwin',
                        None: False}[s.get('if')]:
                    continue
                bundles.append(name.replace('${{ matrix.target }}', row['target']))
        self.assertEqual(sorted(bundles), ['perry-cross-' + target for target in (
            'aarch64-apple-darwin', 'aarch64-apple-ios', 'aarch64-apple-ios-sim',
            'aarch64-linux-android', 'aarch64-pc-windows-msvc', 'x86_64-apple-darwin',
            'x86_64-linux-android', 'x86_64-pc-windows-msvc')])

    def test_cross_bundle_holds_every_archive_or_fails(self):
        script = (ROOT / 'scripts/release/stage_cross_bundle.sh').as_posix()
        package = step('build', 'Package the Apple cross bundles')
        package = package.replace('./scripts/release/stage_cross_bundle.sh', f'bash "{script}"')
        package = package.replace('./scripts/release/check_stdlib_runtime_build.sh', 'echo CHECKED')
        package = package.replace('${{ matrix.target }}', 'aarch64-apple-darwin')
        triples = {'aarch64-apple-darwin': 'libperry_ui_macos.a', 'aarch64-apple-ios': 'libperry_ui_ios.a',
                   'aarch64-apple-ios-sim': 'libperry_ui_ios.a'}
        common = ['libperry_runtime.a', 'libperry_stdlib.a', 'libperry_runtime.a.gc-effects']
        for lost in [None, *((t, lib) for t, ui in triples.items() for lib in [*common, ui])]:
            with self.subTest(lost=lost), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                (root / 'Cargo.toml').write_text('[workspace.package]\nversion = "1.2.3"\n')
                for triple, ui in triples.items():
                    libs = root / 'target' / triple / 'prod'
                    libs.mkdir(parents=True)
                    for lib in [*common, ui]:
                        if lost != (triple, lib):
                            (libs / lib).write_text(f'{triple} {lib}')
                result = shell(package, cwd=root, env={'SOURCE_REVISION': SHA}, timeout=60)
                if lost:
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn(f'target/{lost[0]}/prod/{lost[1]} is missing', result.stdout)
                    self.assertFalse((root / f'perry-cross-{lost[0]}.tar.gz').exists())
                    continue
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertIn('CHECKED target/aarch64-apple-darwin/prod', result.stdout)
                for triple, ui in triples.items():
                    archive = root / f'perry-cross-{triple}.tar.gz'
                    self.assertEqual(Path(f'{archive}.sha256').read_text().replace('*', '').split(),
                                     [hashlib.sha256(archive.read_bytes()).hexdigest(), archive.name])
                    with tarfile.open(archive) as tar:
                        if os.name != 'nt':
                            self.assertEqual(tar.getmember('.').mode, 0o755)
                        files = {Path(m.name).name: tar.extractfile(m).read() for m in tar if m.isfile()}
                    manifest = json.loads(files.pop('manifest.json'))
                    self.assertEqual(manifest, {
                        'schema_version': 1, 'perry_version': '1.2.3', 'source_revision': SHA,
                        'target_triple': triple,
                        'files': [{'path': lib, 'sha256': hashlib.sha256(files[lib]).hexdigest(),
                                   'size': len(files[lib])} for lib in [*common, ui]]})
                    self.assertEqual(files, {lib: f'{triple} {lib}'.encode() for lib in [*common, ui]})

    def test_stdlib_runtime_check_refuses_a_runtime_without_a_function(self):
        runtime = '0 T _js_gc_init\n0 T _js_regexp_literal\n0 T _rust_private\n'
        for stdlib, error in [(runtime + '0 T _js_fetch_with_options\n', None),
                              ('0 T _js_gc_init\n', '_js_regexp_literal'),
                              ('', 'missing, empty or unreadable'),
                              (None, 'missing, empty or unreadable')]:
            with self.subTest(stdlib=stdlib), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                (root / 'libperry_runtime.a').write_text(runtime)
                if stdlib is not None:
                    (root / 'libperry_stdlib.a').write_text(stdlib)
                llvm_nm = root / 'bin/llvm-nm'
                llvm_nm.parent.mkdir()
                llvm_nm.write_text('#!/bin/bash\ncat "$3"\nexit 1\n')
                llvm_nm.chmod(0o755)
                result = shell('scripts/release/check_stdlib_runtime_build.sh "$1"', tmp, env={
                    'LLVM_SYS_231_PREFIX': tmp})
                self.assertEqual(result.returncode == 0, error is None, result.stdout + result.stderr)
                self.assertIn(error or 'ok: ', result.stdout)

    def test_every_build_of_the_release_names_its_commit(self):
        # Without it perry does not build where git fails (the glibc container
        # has no git), and the runtime's identity differs between archives.
        builds = re.compile(r'\b(?:cargo|mbx) build\b|wasi_build_runtime\.py|scripts/build/linux_')
        shipped = '${{ needs.preflight.outputs.checkout-sha }}'
        # The priming job checks out the run's commit and ships nothing.
        expected = {'build': shipped, 'build-cross': shipped,
                    'prime-macos-x86_64-cache': '${{ github.sha }}'}
        found = {name: job.get('env', {}).get('PERRY_BUILD_COMMIT') for name, job in JOBS.items()
                 if any(builds.search(s.get('run', '')) for s in job.get('steps', ()))}
        self.assertEqual(found, expected)
        wasi = yaml.safe_load((ROOT / '.github/workflows/release-wasi.yml').read_text())['jobs']
        self.assertEqual({name: job['env'].get('PERRY_BUILD_COMMIT') for name, job in wasi.items()},
                         {'runtime': '${{ inputs.checkout-sha }}'})

        containers = 0
        for path in sorted((ROOT / '.github/workflows').glob('*.yml')):
            for job in yaml.safe_load(path.read_text())['jobs'].values():
                for run in (s.get('run', '') for s in job.get('steps', ())):
                    run = re.sub(r'(?m)^\s*#.*$', '', run).replace('\\\n', ' ')
                    for command in re.findall(r'(?m)^.*\bdocker run\b.*$', run):
                        if builds.search(command):
                            containers += 1
                            self.assertRegex(command, r'\s--env PERRY_BUILD_COMMIT\s', path.name)
        self.assertGreaterEqual(containers, 2)

    @unittest.skipIf(os.name == 'nt', 'runs the shell steps of a Linux or macOS runner')
    def test_musl_target_flags_stay_out_of_the_host_analyzer_build(self):
        # A crt-static glibc host cannot build the analyzer's proc-macros.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            target = 'x86_64-unknown-linux-musl'
            script = (ROOT / 'scripts/build/linux_musl.sh').read_text().replace('/opt/perry-musl', tmp)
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
                    result = shell('date() { echo 20261023; }\ngh() { echo v1.2.2; }\n' + source, cwd=root, env={
                        'EVENT': event, 'NIGHTLY': nightly, 'RELEASE_TAG': release_tag,
                        'CUT_RELEASE': '', 'EXISTING_TAG': '', 'CANDIDATE_SHA': sha,
                        'ASSETS_FROM_RUN': '', 'PUBLISH_NPM': '',
                        'REPO': 'PerryTS/perry', 'SHA': sha, 'REF': 'refs/heads/main', 'REF_NAME': 'main',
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

    def test_a_nightly_must_be_ahead_of_the_last_stable_release(self):
        source = step('preflight', 'Resolve run mode')
        for version, accepted in [('0.6.0', True), ('0.5.1666', True), ('0.5.1665', False),
                                  ('0.5.999', False), ('0.5.1663', False)]:
            with self.subTest(version=version), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                (root / 'Cargo.toml').write_text(f'[workspace.package]\nversion = "{version}"\n')
                result = shell('gh() { echo v0.5.1665; }\n' + source, cwd=root, env={
                    'EVENT': 'schedule', 'NIGHTLY': 'true', 'RELEASE_TAG': '', 'CUT_RELEASE': '',
                    'EXISTING_TAG': '', 'CANDIDATE_SHA': SHA, 'ASSETS_FROM_RUN': '', 'PUBLISH_NPM': '',
                    'REPO': 'PerryTS/perry', 'SHA': SHA, 'REF': 'refs/heads/main', 'REF_NAME': 'main',
                    'RUN_NUMBER': '1', 'RUN_ATTEMPT': '1', 'GITHUB_OUTPUT': str(root / 'output')})
                self.assertEqual(result.returncode == 0, accepted, result.stdout + result.stderr)
                self.assertEqual('set_version.sh' in result.stdout, not accepted)

    def test_set_version_refuses_what_is_not_greater(self):
        manifest = (ROOT / 'Cargo.toml').read_text()
        current = re.search(r'(?ms)^\[workspace\.package\].*?^version = "([^"]+)"', manifest)[1]
        for args in [(), (current,), ('0.0.1',), ('99.0',), ('99.0.0-rc.1',), ('99.0.0', '--force')]:
            with self.subTest(args=args):
                result = shell('scripts/release/set_version.sh "$@"', *args)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(current, result.stderr)
        self.assertEqual((ROOT / 'Cargo.toml').read_text(), manifest)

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

    @unittest.skipIf(os.name == 'nt', 'runs the shell steps of a Linux or macOS runner')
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
        for path in ['scripts/build/linux-glibc-2.31.Dockerfile', '.github/workflows/release-packages.yml']:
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
        fragment = source[source.index('existing=""'):source.index('./scripts/release/cut_release_notes.sh')]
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

    @unittest.skipIf(os.name == 'nt', 'runs the shell steps of a Linux or macOS runner')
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
  if [ "$1" = scripts/release/publish/platform-visibility.mjs ]; then return 1; fi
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

    def test_intel_llvm_is_saved_before_anything_else_can_cut_the_job(self):
        steps = {s['name'].removesuffix(' (macOS x86_64)'): s for s in LLVM_STEPS}
        self.assertEqual(list(steps)[:5], [
            'Download LLVM 23 archive', 'Unpack or build LLVM 23', 'Pack LLVM 23', 'Save LLVM 23',
            'LLVM 23 (macOS, brew)'])
        download, build, pack, save, brew = list(steps.values())[:5]
        for optional in (download, build, pack, save):
            self.assertIs(optional['continue-on-error'], True)
        for intel_only in (download, build):
            self.assertEqual(intel_only['if'], "runner.os == 'macOS' && runner.arch == 'X64'")
        self.assertEqual(brew['env'], {'PREFIX': '${{ steps.llvm-build.outputs.prefix }}'})
        self.assertEqual(
            pack['if'],
            "(steps.llvm-build.outputs.built == 'true' || (steps.llvm-build.outputs.prefix != ''"
            " && steps.llvm-download.outputs.old == 'true')) && github.ref == 'refs/heads/main'"
            ' && contains(fromJSON(\'["schedule", "push", "workflow_dispatch"]\'), github.event_name)')
        self.assertEqual(save['if'], "steps.llvm-pack.outputs.packed == 'true'")
        self.assertTrue(save['uses'].endswith('/upload-artifact'))
        self.assertEqual(save['with']['path'], '${{ runner.temp }}/llvm23.tar')
        self.assertEqual((save['with']['retention-days'], save['with']['overwrite']), (90, True))
        # The recipe names the archive: other flags or another LLVM, another name.
        recipe = '.github/actions/setup-llvm23/build-llvm-macos.sh'
        self.assertTrue((ROOT / recipe).is_file())
        name = "llvm23-macos-x86_64-${{ hashFiles('" + recipe + "') }}"
        self.assertEqual((download['env']['NAME'], save['with']['name']), (name, name))
        for job in ('prime-macos-x86_64-cache', 'build'):
            self.assertEqual(JOBS[job]['permissions'], {'contents': 'read', 'actions': 'read'})
        # LLVM is an artifact of the release run, and no release asset.
        for job in JOBS.values():
            for used in job.get('steps', ()):
                if used.get('uses', '').endswith('/download-artifact') and 'name' not in used['with']:
                    self.assertRegex(used['with']['pattern'], r'^(!llvm23-macos-\*|(?!llvm|\*).+)$')

    @unittest.skipIf(os.name == 'nt', 'runs the shell steps of a Linux or macOS runner')
    def test_intel_llvm_is_unpacked_or_built_or_left_to_brew(self):
        build, pack, brew = (llvm_step(n) for n in (
            'Unpack or build LLVM 23', 'Pack LLVM 23', 'LLVM 23 (macOS, brew)'))
        config = ('#!/bin/bash\n[ "$1" != --version ] || { echo 23.1.8; exit; }\n'
                  'lib="${0%/bin/*}/lib/libLLVMCore.a"\n'
                  '[ -f "$lib" ] || { echo "error: missing: $lib" >&2; exit 1; }\n')
        tools = {
            # The build of the real recipe: `cut` is a compile that is killed.
            'curl': 'while [ "$1" != -o ]; do shift; done; cp "$SOURCE" "$2"\n',
            'shasum': 'cat > /dev/null; [ "$CASE" != tampered ]\n',
            'cmake': r'''echo "$*" >> "$ROOT/cmake"
for arg; do case "$arg" in -DCMAKE_INSTALL_PREFIX=*) echo "${arg#*=}" > "$ROOT/dest" ;; esac; done
[ "$1" = --build ] || exit 0
mkdir -p "$(cat "$ROOT/dest")/bin"
[ "$CASE" != cut ] || kill -9 "$PPID"
cp -R "$ROOT/llvm/." "$(cat "$ROOT/dest")"
''',
            'brew': r'''echo "$*" >> "$ROOT/brew"
[ "$1" != --prefix ] || echo "$ROOT/llvm"
''',
            'sysctl': 'echo 4\n'}
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for directory in ('tools', 'llvm/bin', 'llvm/lib', 'source/llvm-project'):
                (root / directory).mkdir(parents=True)
            for tool, source in tools.items():
                (root / 'tools' / tool).write_text('#!/bin/bash\n' + source)
                (root / 'tools' / tool).chmod(0o755)
            (root / 'llvm/bin/llvm-config').write_text(config)
            (root / 'llvm/bin/llvm-config').chmod(0o755)

            def tar(name, directory):
                subprocess.run(['tar', '-cf', str(root / name), '-C', str(root / directory), '.'],
                               check=True)
                return (root / name).read_bytes()

            tar('source.tar', 'source')
            incomplete = tar('incomplete.tar', 'llvm')
            (root / 'llvm/lib/libLLVMCore.a').write_text('core' * 5000)
            good = tar('good.tar', 'llvm')
            head = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=ROOT, text=True).strip()
            # case, downloaded archive, is it old -> source of LLVM, is it saved
            for case, archive, old, used, saved in (
                    ('hit', good, 'false', 'archive', False),
                    ('old', good, 'true', 'archive', True),
                    ('miss', None, '', 'build', True),
                    ('damaged', good[:len(good) // 2], 'false', 'build', True),
                    ('damaged old', good[:len(good) // 2], 'true', 'build', True),
                    ('incomplete', incomplete, 'false', 'build', True),
                    ('tampered', None, '', 'brew', False),
                    ('cut', None, '', 'brew', False)):
                with self.subTest(case=case):
                    temp = root / 'runner temp'
                    shutil.rmtree(temp, ignore_errors=True)
                    temp.mkdir()
                    for log in ('cmake', 'brew', 'out', 'env'):
                        (root / log).write_text('')
                    if archive:
                        (temp / 'llvm23.tar').write_bytes(archive)
                    env = {'PATH': f"{root / 'tools'}{os.pathsep}{os.environ['PATH']}",
                           'ROOT': tmp, 'CASE': case, 'SOURCE': str(root / 'source.tar'),
                           'RUNNER_TEMP': str(temp), 'GITHUB_SHA': head,
                           'ACTION_DIR': str(ROOT / '.github/actions/setup-llvm23'),
                           'DOWNLOADED': 'true' if archive else '', 'OLD': old,
                           'GITHUB_OUTPUT': str(root / 'out'), 'GITHUB_ENV': str(root / 'env')}

                    def outputs():
                        return dict(line.split('=', 1) for line in (root / 'out').read_text().splitlines())

                    result = shell(build, env=env)
                    self.assertEqual(result.returncode == 0, used != 'brew',
                                     result.stdout + result.stderr)
                    out = outputs()
                    self.assertEqual(out, {} if used == 'brew' else {
                        'prefix': str(temp / 'llvm23'), **({'built': 'true'} if used == 'build' else {})})
                    self.assertEqual('install-distribution' in (root / 'cmake').read_text(),
                                     used == 'build' or case == 'cut')

                    # The pack step runs under the condition asserted above.
                    if 'built' in out or ('prefix' in out and old == 'true'):
                        # A release rebuilt from a tag has another commit checked out.
                        result = shell(pack, env={**env, 'GITHUB_SHA': SHA, 'BUILT': out.get('built', '')})
                        self.assertEqual((result.returncode, outputs()), (0, out))
                        result = shell(pack, env={**env, 'BUILT': out.get('built', '')})
                        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                        again = root / 'again'
                        shutil.rmtree(again, ignore_errors=True)
                        again.mkdir()
                        subprocess.run(['tar', '-xf', str(temp / 'llvm23.tar'), '-C', str(again)], check=True)
                        self.assertTrue((again / 'lib/libLLVMCore.a').is_file())
                        self.assertTrue(os.access(again / 'bin/llvm-config', os.X_OK))
                    self.assertEqual('packed' in outputs(), saved)
                    self.assertEqual((temp / 'llvm23.tar').exists(), saved)

                    result = shell(brew, env={**env, 'PREFIX': out.get('prefix', '')})
                    self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                    self.assertEqual('install llvm@23' in (root / 'brew').read_text(), used == 'brew')
                    prefix = root / 'llvm' if used == 'brew' else temp / 'llvm23'
                    self.assertEqual((root / 'env').read_text(), f'LLVM_SYS_231_PREFIX={prefix}\n')

    @unittest.skipIf(os.name == 'nt', 'runs the shell steps of a Linux or macOS runner')
    def test_intel_llvm_comes_only_from_a_release_run_of_main(self):
        download = llvm_step('Download LLVM 23 archive')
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
                        z.writestr('llvm23.tar', f'llvm {number}')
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
                reply('actions_artifacts_name_llvm_per_page_100', {'artifacts': artifacts})
                (root / 'out').write_text('')
                result = shell(download, cwd=root, env={
                    'PATH': f"{root / 'bin'}{os.pathsep}{os.environ['PATH']}",
                    'REPLIES': str(root / 'replies'), 'RUNNER_TEMP': tmp, 'NAME': 'llvm',
                    'GITHUB_REPOSITORY': 'o/r', 'GITHUB_OUTPUT': str(root / 'out')})
                tar, out = root / 'llvm23.tar', (root / 'out').read_text()
                self.assertFalse((root / 'llvm23.reply').exists())
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertEqual(tar.read_text(), 'llvm 2' if taken else 'llvm 1')
                old = 'true' if not taken or name == 'old' else 'false'
                self.assertEqual(out, f'downloaded=true\nold={old}\n')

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

    @unittest.skipIf(os.name == 'nt', 'runs the shell steps of a Linux or macOS runner')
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
