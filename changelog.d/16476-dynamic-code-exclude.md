`perry.dynamicCode.exclude` in package.json leaves runtime subsystems out of a
program with run-time `new Function` / `eval` bodies. The deny-list names
groups (`intl`, `temporal`, `diagnostics`, `ipc`, `http2`, `node-test`, `url`)
that dynamic code, or a `globalThis` value used with a run-time key, would
otherwise force into the link (a `process.getBuiltinModule` call counts as one);
static uses keep theirs (including a literal global name such as
`Reflect.get(globalThis, "Temporal")`), and nothing is excluded by default. An unknown or non-excludable name
fails the compile. A `globalThis` escape is now recorded apart from the static
`Temporal`, diagnostics, `Intl` and URL uses it used to be folded into.
