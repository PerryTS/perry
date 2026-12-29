# Debugging

This page helps when a compiled program crashes, does the wrong thing or is slow. To see
where a program is, use a debugger; to see what the compiler did, use the flags further
down.

## Use a debugger

`--debug-symbols` keeps the line numbers of your source in the program:

```bash
perry compile app.ts -o app --debug-symbols
lldb ./app
(lldb) breakpoint set --file app.ts --line 12
(lldb) run
```

`gdb` works too. Breakpoints, steps and the list of calls work. **The values of variables
cannot be shown**: print them with `console.log`.

- On macOS keep `app.dSYM`, which Perry writes, next to the program.
- On Windows the lines are in the `.pdb` file.
- A line that only calculates may have no place to stop. The debugger then stops at the next
  one that calls a function or reads a property.
- Functions are named `perry_fn_<module>__<name>`.
- The program is still optimized, so steps can jump. Add `--debug` for a plainer program.

**VS Code**: install the extension CodeLLDB and add to `launch.json`:

```json
{
  "type": "lldb",
  "request": "launch",
  "name": "Debug Perry binary",
  "program": "${workspaceFolder}/app"
}
```

**Xcode**: compile in a build phase, then set breakpoints in the `.ts` file:

```bash
perry compile "$SCRIPT_INPUT_FILE" -o "$BUILT_PRODUCTS_DIR/app" --debug-symbols
```

There is no `--inspect` as in Node.js, so Chrome's developer tools cannot connect.

## The program compiles to the wrong thing

```bash
perry compile app.ts --trace hir,llvm --focus parseRow
```

`--trace` writes out the stages of the compiler: `hir` is its internal form of the
program, `llvm` the code it gives to LLVM, in `.perry-trace/llvm/`. `--focus` limits
`hir` to functions, methods and classes whose name contains the text, and without
`--trace` it means `--trace hir`. `--print-hir` prints the whole internal form.
`--trace llvm` compiles everything again.

To find out whether a fast path is at fault, turn it off: `--disable-buffer-fast-path`
for `Buffer` and `Uint8Array`. `--verify-native-regions` checks how the compiler stores
values and stops at a mistake.

## A server on Linux hangs or grows

Take the evidence before you restart it. This script of Perry's repository looks at the process from outside, through `/proc`, so it
also works when the event loop is blocked. It does not stop or signal the program:

```bash
curl -fsSLO https://raw.githubusercontent.com/PerryTS/perry/main/scripts/debug/capture_linux_incident.py
python3 capture_linux_incident.py <pid> --output ./incident --perf-seconds 10
```

Run it as the user of the service. For memory that grows, take a minute of samples, once when it is healthy and once later:

```bash
python3 capture_linux_incident.py <pid> --output ./growth --samples 61 --interval 1
```

`summary.json` has the growth of memory and the CPU time of each thread; 100% is one busy core. To see which function is
running, `perf` must be installed: `perf report --stdio -i ./incident/perf.data`. The other stacks are those of the kernel.
Keep a copy of the program beside it.

It does not read variables, arguments or the memory of your program, but it does contain paths and addresses. Look at it before
you share it.

## The program is slow {#the-program-is-slow}

`--opt-report` finds out why. Perry is fast where it can prove the type of a value. The report lists the values
where it could not, and why:

```console
$ perry compile batch.ts -o batch --opt-report
Representation summary
----------------------
  Ptr<Shape>          0 selected /    4 denied   (0% of 4 candidates)
  I32/U32/Str         3 selected /    0 denied   (100% of 3 candidates)
...
  batch.ts :: local `acc` [loop depth 0]
      in function totalsRow -> Boxed
      ptr-shape rule 2 (containment)
      returned from this function. Return positions do not carry a shape
      fact yet, so returning a record forfeits its proof.
```

For each value the report says whether you can change it in your source, whether the
code really uses several types, or whether it is a limit of Perry. It also says how deep
in loops the value is, and whether it is in a callback of `map`, `sort` or the like: look
at those first.

The report goes to stderr. `--opt-report=json` has the same data for tools, and
`PERRY_OPT_REPORT=1` or `json` does the same as the flag. `--explain-lowering` reports
the same subject from the side of the compiled code.

## Which types Perry proved (`--emit-types`)

This experimental flag writes your source to a directory, with the types that Perry
proved added to it. JavaScript files become TypeScript files:

```console
$ perry compile label.js -o label --emit-types typed
$ cat typed/label.ts
function label(k: number): number {
  const s = "item";
  let parts: string = "";
  for (let j: number = 0; j < k; j++) parts += s;
  return parts.length;
}
console.log(label(3));
```

Only what is proved in every case gets a type, so in dynamic code most variables stay
as they were. Perry does not inline calls in this build. It writes nothing if a file
would replace one of your sources.

## Using the types of an earlier run

Perry can use what it saw in one run to make reads of number arrays faster:

```bash
PERRY_TYPED_FEEDBACK=1 perry compile app.ts -o app-capture \
  --typed-feedback-sites sites.json
PERRY_TYPED_FEEDBACK_TRACE=trace.json ./app-capture
python3 scripts/debug/typed_feedback_profile.py \
  --sites sites.json --trace trace.json -o profile.json
perry compile app.ts -o app --typed-feedback-profile profile.json --explain-lowering
```

The script is in Perry's source repository. The profile is only a hint: the program
still checks every value, so a wrong profile cannot break it. It fits only the same
source, target, options and version of Perry. Perry reports what it cannot use, and
goes on.

## What gets compiled

```bash
PERRY_COLLECT_ONLY=1 perry compile src/index.ts --cache-dir /tmp/graph
```

This stops after reading the modules and writes `audit.json` and `module-graph.json` to
the cache directory.

Perry leaves out modules that are only re-exported and never used, if nothing in them
runs when they load, or if their package says `sideEffects: false`.
`PERRY_NO_REEXPORT_PRUNE=1` turns that off.

## The garbage collector

`--statepoint-report` lists the calls at which the garbage collector must find live
values, and how many there are. `--statepoint-report=json` has the same data for tools.
See [Garbage collector](../internals/garbage-collector.md).

## The whole-program analysis

`--facts dev` stops at the first value that the analysis cannot know. See
[Values that the analysis cannot know](performance.md#values-that-the-analysis-cannot-know).
