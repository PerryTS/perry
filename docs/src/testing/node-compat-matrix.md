# Node.js module exports

A quick check of whether a module such as `node:fs` exports the same names as in Node, with the same
`typeof`. Use it when you add functions to a Node module. How they behave is tested by the [program
cases](test-structure.md#program-cases).

```bash
cargo build --release -p perry
node scripts/test/node_compat_matrix.mjs --module fs                    # one module
node scripts/test/node_compat_matrix.mjs --only fs.readFileSync,path.join
```

The first run downloads the Node version of `external-tools.json` (`tools.node`), checks its hash
and keeps it in `.cache/node-pin/`. Each module is tried as `fs` and as `node:fs`:

| Result | Meaning |
|---|---|
| `match` | The same names and types |
| `shape-diff` | Something is missing, extra or of another type |
| `perry-unresolved` | Node has the module; Perry did not compile or run it |
| `perry-extra` | Perry accepts a form that Node does not, such as `test` for `node:test` |
| `both-unresolved` | Neither has it |
| `skip` | Importing it alone says nothing; `tests/parity/node-compat-matrix.skip.json` has the reason |

If Node knows both forms of a name, both must be equal in Perry.

## The baseline

```bash
node scripts/test/node_compat_matrix.mjs --check             # fails if a module got worse
node scripts/test/node_compat_matrix.mjs --update-baseline   # writes the baseline
```

CI runs `--check` every night (suite `node-compat-matrix`). With `--module`, both commands touch
only that module. They refuse `--only` and `--method`.

The baseline, `tests/parity/node-compat-matrix.baseline.json`, belongs to one platform and one
version of Node, because modules such as `os` differ between them. `--check` refuses to run on
another, so on your machine use the first commands. The file says which platform; to change it,
write it again there and move the job too.

## A newer Node

1. Change `tools.node.version` in `external-tools.json` and the `sha512` of each platform. Compare
   the downloads with `SHASUMS256.txt` of that version first.
2. Run `--update-baseline`.
3. Read the difference: new exports of Node are expected, something that Perry lost is not.
