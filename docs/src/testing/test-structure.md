# Test structure

Where a new test goes, and what makes it run. Read it before you add one. The commands are in
[Building from source](../contributing/building.md#test-a-change).

## Where a test goes

Ask what the test must see:

| It checks | It is | It goes in |
|---|---|---|
| what a program prints or how it exits, and Node does the same | a program compared with Node | `tests/parity/<subject>/` |
| the same for an API that only Perry has | a program with its expected output | `tests/parity/perry/<api>/` |
| the same, while the garbage collector is under stress | a program | a `gc/` or `representation/` folder of its subject |
| a rule inside the implementation: rooting, layout, order, allocation | a Rust unit test | beside the code |
| the form of the HIR or the LLVM IR | a Rust test | beside the lowering, or in `crates/<crate>/tests/` if it needs the public API |
| a message, an error of the compiler, the command line | a Rust test that runs `perry` | `crates/perry/tests/` |
| a page made with `--target web` | a browser test | [`tests/web-runtime/`](web-runtime.md) |
| the ECMAScript specification | a Test262 case | the pinned suite; never write one |

A Rust test that only compares output which Node prints too belongs in `tests/parity/`. A program
that tries to see something inside the runtime belongs beside the code.

A pull request runs the suites under `crates/*/tests/` only when your change names them, so what
must hold after every change goes beside the code or in `tests/parity/`. [CI tiers](ci-tiers.md)
says what runs when.

## Program cases

```text
tests/parity/
  node-suite/<module>/    one Node.js module
  language/<area>/        JavaScript: object, string, json, regex, promise, class, …
  typescript/<feature>/   syntax that only TypeScript has: enum, namespace, decorators, …
  perry/<api>/            what only Perry has
  npm/<package>/          a package compiled with Perry
    …/gc/                 finds a pointer that the collector missed
    …/representation/     forces one way to store values
    …/fixtures/           files that a case reads or imports; never a case
  expected/<same path>    the output, where Perry differs from Node on purpose
```

- **The folder decides** who owns a case, which jobs run it and which snapshot judges it. Name the
  file for what it checks, such as `array/push-while-iterating.ts`, without an issue number.
- **Every program in a subject is a case**, except below `fixtures/` and `node_modules/`. Its
  extension selects the module type, as in Node.
- **A case in `gc/` or `representation/` runs in every mode of the collector**
  (`scripts/gc/gc_repsel_matrix.sh`). Putting it there is enough.
- **A comment at the top can set arguments, variables or a reason to skip.** See
  [tests/parity/README.md](https://github.com/PerryTS/perry/blob/main/tests/parity/README.md#case-headers).
- **Listen on port 0.** If a constant must hold a fixed port, put `port` in its name: the runner
  then never runs two such cases together.
- **If a case depends on time or on the load of the machine**, the runner tries it again on a
  quiet machine, and reports that.

`tests/fixtures/programs/` holds older programs that need a screen, a device or a terminal. It takes
no new files. Add a `.ts` file that moves out of it to `tests/parity/compile-smoke.txt`, or it is no
longer compiled alone.

`scripts/parity.py` compares output and exit code with Node:

| Mode | What it tests |
|---|---|
| `--mode fast` | With the runtime you built |
| `--mode auto` | With the runtime that Perry reduces for each program, which is what users get |
| `--mode web` | `--target web`, run in Node |
| `--mode web-legacy` | `--target web-legacy`, run in Node |

A snapshot per platform and mode lists the cases that do not pass, with an issue and a reason. A
case that starts to pass is red until you remove it. A crash is never accepted.

## Files that run only from a list {#registered-files}

Most suites run every file in their folder. A few read a list, and a file that is not on it runs
never, without an error:

| List | Files |
|---|---|
| `tests/features/feature_matrix.toml` | `tests/features/probes/**/*.ts` |
| `benchmarks/gates/compiler_output/workloads.toml` | `benchmarks/gates/compiler_output/fixtures/**/*.ts` |
| `tests/integration/wasi/p1-host/cases.txt` | `tests/integration/wasi/p1-host/cases/*.ts` |
| A `mod` line in the parent module | Rust test files below the first level of `tests/` |

`lint` finds a missing one and prints which list it belongs in:

```bash
python3 scripts/check/check_test_registration.py          # the check
python3 scripts/check/check_test_registration.py --list   # what it covers
```

Add the file to its list. If it only helps another test, add it to `exclusions` in that script, with
the reason. For a new suite, run the whole folder; use a list only when each entry carries more than
a name.

Scripts in `tests/tooling/` and `tests/integration/` need a workflow or a runner that starts them,
and nothing checks that. The exception is `tests/integration/compiler/`, where
`run_compiler_scripts.sh` runs all.
