# Embedding Files

`--embed` puts files inside the program, so that it runs without them on disk:

```bash
perry compile server.ts --embed "./dist/**" --embed ./logo.png -o myapp
```

A pattern is a file, a directory or a glob, relative to the project directory. The
patterns of `embed` in the `[compile]` section of `perry.toml` and of `perry.embed`
in `package.json` are added to it.

Embedding works for programs that run on the system that builds them: macOS, Linux
and Windows. It does not work with a `--target` for another system. On Windows it
needs LLVM's `clang` on `PATH`, or its path in `PERRY_LLVM_CLANG`.

## Reading the files

```typescript,no-test
import { embeddedFiles, readEmbedded } from "perry";
import { readFileSync } from "fs";

for (const f of embeddedFiles()) {
  // f.name ("dist/index.html"), f.size, f.type (MIME type)
  app.get("/" + f.name, (_, reply) => reply.type(f.type).send(readEmbedded(f.name)));
}

const html = readFileSync("$perryfs/dist/index.html", "utf8");
```

`$perryfs/<path>` always means the embedded file. A relative path without it, such
as `dist/index.html`, also finds the embedded file first, **even if a file with that
name is on disk**. Use an absolute path to read the one on disk. Writing always goes
to disk. A child process cannot use an embedded file as its `stdio`.

An import with `type: "file"` embeds its file and gives you the path:

```typescript,no-test
import sound from "./sound.mp3" with { type: "file" };
```

Every compile writes `assets.json` to the [cache directory](cache-dir.md): a list of
the embedded files with their origin, size and SHA-256.

## node:sea

With `--sea` the embedded files are also the assets of Node's `node:sea` module:

```bash
perry compile server.ts --sea --embed "./dist/**" -o myapp
```

`isSea()` is then true. `getAssetKeys()`, `getAsset()` and `getAssetAsBlob()` work.
`getRawAsset()` and Node's `useVfs` setting are not supported.

## Asset modules

Some projects create a module that lists the files of a directory before they build.
`--asset-module` does that step:

```bash
perry compile src/index.ts --asset-module 'web-ui.gen.ts=../app/dist' -o app
```

The default export of `web-ui.gen.ts` maps each file name below the directory to its
embedded path. Source maps are left out. The directory must exist and hold files,
so build it first.

## Files of a Bun program

A program made with `bun build --compile` reads its files from `/$bunfs/root/`. If you
have extracted them to a directory, name it with `--bunfs-root`:

```bash
perry compile --bunfs-root ./extracted/root ./extracted/root/entry.js -o app
```

Imports and `require` calls below `/$bunfs/root/` use that directory, and the files
that the source names are embedded under their Bun path. The program does not need the
directory afterwards.

## From C

A native addon can read the embedded files with `perry_vfs_read_file_v1`, which
`crates/perry-runtime/include/perry_vfs.h` declares:

```c
const uint8_t path[] = "$perryfs/message.txt";
const uint8_t *data = NULL;
size_t size = 0;
perry_vfs_status status =
    perry_vfs_read_file_v1(path, sizeof(path) - 1, &data, &size);
```

On `PERRY_VFS_OK`, `data` stays valid until the program ends. Do not change or free it.
A missing file gives `PERRY_VFS_NOT_FOUND`.
