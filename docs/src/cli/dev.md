# Watch Mode (`perry dev`)

```bash
perry dev src/main.ts                        # build, start, and repeat on every change
perry dev src/server.ts -- --port 3000       # arguments for the program
perry dev src/app.ts --watch shared/         # watch one more directory
```

Perry watches the project directory: the nearest one with a `package.json` or
`perry.toml`. When a `.ts`, `.tsx`, `.mts`, `.cts`, `.json` or `.toml` file changes, it
stops the program, builds it and starts it again. If the build fails, it waits for the
next change. It does not watch `node_modules`, `target`, `.git`, `dist`, `build`,
`.perry-dev` and `.perry-cache`.

The builds are [debug builds](flags.md#debug-builds). The next build reuses the modules
that did not change.

## State that survives a restart

A `perry/ui` `State` that holds a number or a boolean keeps its value. Strings, objects
and arrays start fresh. Perry matches the states by the order in which the program
creates them, so adding or removing one can give the later ones a wrong value. A new
`perry dev` starts clean.

Only a `State` that a widget reads is kept.

## Settings

[Environment variables](environment.md#perry-dev) lists the variables that change
`perry dev`. `PERRY_LL_OPT_LEVEL` there optimizes the program; `s` is the level of a
normal build.
