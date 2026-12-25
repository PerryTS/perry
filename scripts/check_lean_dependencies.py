#!/usr/bin/env python3
"""Assert pull-on-use dependency boundaries in Cargo's selected graphs.

Normal/build edges only: test oracles do not ship. Run packages separately so
workspace feature unification cannot conceal a missing or unwanted dependency.
"""
import argparse
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def graph(package, features=None, defaults=False, offline=False, *, parents_of=None):
    cmd = ['cargo', 'tree', '--locked', '-p', package, '--edges', 'normal,build',
           '--prefix', 'none', '--format', '{p}']
    if parents_of:
        cmd += ['--invert', parents_of, '--depth', '1']
    if offline:
        cmd.append('--offline')
    if not defaults:
        cmd.append('--no-default-features')
    if features:
        cmd += ['--features', features]
    result = subprocess.run(cmd, cwd=ROOT, check=True, capture_output=True, text=True)
    names = {line.split()[0] for line in result.stdout.splitlines() if line.strip()}
    root = parents_of or package
    assert root in names, f'{root}: empty/unrecognized graph'
    if parents_of:
        names.remove(root)
    return names


def verify(names, *, absent=(), present=()):
    unwanted = set(absent) & names
    missing = set(present) - names
    assert not unwanted, f'unwanted dependencies: {sorted(unwanted)}'
    assert not missing, f'missing required dependencies: {sorted(missing)}'


def verify_p256(parents, *, signing):
    # TLS verifies certificates in both builds. Only the full CLI signs Apple tokens.
    if signing:
        verify(parents, present=['perry'])
    else:
        assert parents == {'perry-tls-session'}, f'unexpected dev-cli p256 parents: {sorted(parents)}'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--offline', action='store_true')
    args = parser.parse_args()
    cases = [
        ('perry', 'dev-cli', False, ['jsonwebtoken', 'chrono', 'env_logger', 'indicatif', 'dotenvy', 'regex', 'regex-automata', 'bzip2', 'ppmd-rust', 'deflate64'], []),
        ('perry', None, True, ['jsonwebtoken', 'chrono', 'env_logger', 'indicatif', 'dotenvy', 'regex', 'regex-automata', 'bzip2', 'ppmd-rust', 'deflate64'], ['p256']),
        ('perry', 'extended-zip', True, [], ['bzip2', 'ppmd-rust', 'deflate64']),
        ('perry-stdlib', None, False, ['uuid', 'chrono'], []),
        ('perry-stdlib', 'crypto', False, ['uuid', 'chrono'], ['getrandom', 'perry-hex', 'perry-base64']),
        ('perry-runtime', None, False, ['resolv-conf', 'lazy_static'], []),
    ]
    for package, features, defaults, absent, present in cases:
        names = graph(package, features, defaults, args.offline)
        verify(names, absent=absent, present=present)
        if package == 'perry' and 'p256' in names:
            parents = graph(package, features, defaults, args.offline, parents_of='p256')
            verify_p256(parents, signing=defaults)
        print(f'OK {package} features={features or "-"} defaults={defaults}: {len(names)} package names')
    for package in ['perry-hex', 'perry-base64']:
        assert graph(package, offline=args.offline) == {package}, f'{package}: codec must stay dependency-free'
    # A planted violation must be rejected (the checker cannot silently pass).
    try:
        verify({'perry-stdlib', 'getrandom'}, absent=['getrandom'])
    except AssertionError:
        pass
    else:
        raise AssertionError('dependency exclusion check failed its sabotage probe')
    for parents, signing in [
        ({'perry-tls-session', 'perry'}, False),
        ({'perry-tls-session', 'other'}, False),
        ({'perry-tls-session'}, True),
    ]:
        try:
            verify_p256(parents, signing=signing)
        except AssertionError:
            continue
        raise AssertionError(f'p256 boundary accepted {parents} with signing={signing}')


if __name__ == '__main__':
    main()
