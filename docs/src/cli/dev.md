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

| Variable | What it does |
|---|---|
| `PERRY_LL_OPT_LEVEL` | Optimize the program; `s` is the level of a normal build. |
| `PERRY_DEV_SESSION=0` | Reuse nothing in memory between two builds. |
| `PERRY_DEV_SESSION_MB=<N>` | Memory that the reused modules may take (default: a quarter of the computer's). Above it, Perry drops them and reads all again. |
| `PERRY_DEV_VERBOSE=1` | Show how much each build reused. |
| `PERRY_DEV_VERIFY=1` | Compare every build with a full one, and fail if they differ. |
