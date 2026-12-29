---
name: port-npm-to-perry
description: Make an npm package work in a program compiled with Perry. Use when a package does not compile, fails at run time, or prints something else than under Node.js.
argument-hint: [package name or path, e.g. "@noble/curves" or "./node_modules/some-pkg"]
allowed-tools: Bash, Read, Edit, Write, Grep, Glob
---

# Make an npm package work with Perry

`$ARGUMENTS` is the package: a name, or a path to its directory. If it is not installed, ask the user
to install it.

Read first: `docs/src/packages/porting.md` (which packages are compiled, addons, common reasons) and
`docs/src/language/limitations.md` (what does not work). They are kept true; do not rely on memory
about what Perry lacks.

## Steps

1. Look at `perry.compilePackages` in the project's `package.json`. If the key is there, the package
   and those it depends on must stand in it and in `perry.allow.compilePackages`. If it is missing,
   Perry compiles all packages.
2. Write a small file that imports the package and uses the functions that the user needs. Run it with
   Node.js, then compile and run it with Perry, and compare the output:

   ```bash
   node test.ts
   perry compile test.ts -o port-test && ./port-test
   ```

3. If it fails, find the cause from the message and the source of the package. A text search for
   `eval` or `Proxy` proves nothing: comments and unused branches match too.
4. Tell the user the cause and the smallest change before you edit the package. In this order, prefer:
   a setting (`codegen`, `packageAliases`, `nativeAddons`), another entry file of the package, a
   change in `node_modules` kept with `patch-package`.
5. If Perry differs from Node.js and the documentation does not say so, it is an error in Perry.
   Reduce it to a small program and show it to the user, instead of changing the package.

## Stop when

- the package needs an addon for V8, NAN or libuv. Suggest a package in plain JavaScript or a native
  binding (`docs/src/native-libraries/overview.md`);
- the package loads JavaScript that is installed after the compile.

Report what works, what you changed, and what the user must repeat after `npm install`.
