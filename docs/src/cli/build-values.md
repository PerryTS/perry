# Build-time Values and Paths

## Replacing a name (`--define`) {#build-time-defines}

`--define NAME=EXPR` replaces a global name, or a dotted name such as
`process.env.API_URL`, with an expression. A string needs its own quotes:

```bash
perry compile src/index.ts \
  --define 'APP_VERSION="1.4.0"' \
  --define 'process.env.API_URL="https://api.example.com"'
```

A local variable or parameter with the same name is not replaced. The value is
JSON or the name of another global.

The `perry.json` file nearest to the entry can hold the same expressions, and
`package.json` can hold plain strings in `perry.define`. The command line wins
over `perry.json`, which wins over `package.json`.

```json
{
  "define": {
    "APP_VERSION": "\"1.4.0\"",
    "MODELS": "{\"provider\":{\"models\":{}}}"
  }
}
```

**Leaving code out.** A CommonJS `require('./x')` that only a dead branch
reaches is not compiled in: `--define process.env.FLAG=undefined` drops the files
behind `if (process.env.FLAG)`. Only defines and `process.platform` decide. A
module that uses `require` in another way than `require('<text>')` keeps every
file.

## Replacing a module

`--module-alias SPECIFIER=FILE` uses `FILE` wherever the program imports
`SPECIFIER`. To replace one file with another, write the first one as a path that
starts with `./`, `../` or `/`:

```bash
perry compile src/index.ts --module-alias 'virtual:config=./config.prod.ts'
perry compile src/index.ts --module-alias './src/db.ts=./src/db.mock.ts'
```

Relative paths start at the directory of the nearest `package.json` or
`perry.toml`. The imports of a replacement file resolve from the place of the
file it replaces.

## Source paths

A program can see where its source was: in `__dirname`, `__filename`,
`import.meta`, `require.resolve`, stack traces and error texts. `--source-root`
makes these paths independent of the build directory:

```bash
perry compile src/index.js --source-root "$PWD" -o app
```

A module at `<DIR>/a/b.js` now sees `/a/b.js`. `--source-root-target /srv/app`
makes it `/srv/app/a/b.js`, and `--source-root-target @entry` uses the directory
in which the program is when it runs. A module outside `<DIR>` keeps its real path,
with a warning. `PERRY_SOURCE_ROOT` and `PERRY_SOURCE_ROOT_TARGET` do the same as
the flags.

Which files the compiler reads, its own messages and `--debug-symbols` do not
change.

## Finding a module at run time

`import.meta.resolve(specifier)` returns a `file://` URL, or a `node:` name for a
built-in module, and does not run the module. A fixed specifier is resolved when
you compile. Another one is resolved when the program runs, from the calling
module, and also finds packages installed later. A missing module throws
`ERR_MODULE_NOT_FOUND`. If the program reads the file behind the URL, ship that
file with it.
