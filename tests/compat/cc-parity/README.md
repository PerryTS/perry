# Claude Code bundle

Compiles the npm bundle of Claude Code with Perry and compares the output of `--help` and
`--version` with the output of Node in this folder. It is a test with one very large program.

It runs on a pull request with the label `run-cc-parity`, or by hand. It is not a required check. It
needs macOS: the program runs in `sandbox-exec` without network, with an empty home directory and
without your variables or keys.

`manifest.json` pins the bundle and the expected files by size and SHA-256. Only `cli.js` is taken
from the package, and none of its install scripts run.

## Run it

```bash
export LLVM_SYS_231_PREFIX="$(brew --prefix llvm)"
cc_work="$(mktemp -d)"
python3 scripts/test/cc_parity_gate.py prepare --work-dir "$cc_work"
python3 scripts/test/cc_parity_gate.py build --work-dir "$cc_work"
python3 scripts/test/cc_parity_gate.py compile --timeout 4500 --work-dir "$cc_work" --perry "$PWD/target/perry-dev/perry"
python3 scripts/test/cc_parity_gate.py check --work-dir "$cc_work"
```

Compiling takes about an hour. `$cc_work/logs/` has the differences. Do not run the bundle with your
own home directory: it writes its settings when it starts.

The harness has tests:
`python3 -m unittest discover -s tests/tooling/compat -p test_cc_parity_gate.py`.

## A newer version

1. Check that the new package still has one `cli.js` with everything in it.
2. Update the version, address, sizes and hashes in `manifest.json`, and run `prepare`.
3. Run `check --work-dir "$cc_work" --node "$(command -v node)"`. It writes `logs/node-help.stdout`
   and `logs/node-version.stdout`.
4. Read what changed, then copy both here and update their sizes and hashes.

Never take the expected output from Perry.
