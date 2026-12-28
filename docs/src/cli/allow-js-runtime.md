# No JavaScript Engine

A Perry program contains no JavaScript engine. Perry compiles the `.js` files of npm
packages in the same way as your TypeScript.

Older versions had an optional engine for packages that did not compile. It is gone, and
with it the `--enable-js-runtime` flag, the `perry.allowJsRuntime` setting and the
`PERRY_ALLOW_JS_RUNTIME` variable. Remove them: `perry compile` stops at the flag with an
error, and ignores the other two.

If a package does not compile, see [Porting packages](../packages/porting.md). For code
that a program creates while it runs, see
[Dynamic code](../language/limitations.md#dynamic-code-and-module-loading). To keep other
ways to run foreign code out of a program, use [`--lockdown`](lockdown.md).
