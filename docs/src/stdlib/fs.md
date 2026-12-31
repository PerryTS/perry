# File system

`node:fs`, `node:fs/promises` and `node:path` work as in Node.js. This page shows the common calls
and the few differences.

```typescript
{{#include ../../examples/stdlib/fs/snippets.ts:read-text}}
```

```typescript
{{#include ../../examples/stdlib/fs/snippets.ts:write-text}}
```

Binary files:

```typescript
{{#include ../../examples/stdlib/fs/snippets.ts:read-binary}}
```

Size and dates:

```typescript
{{#include ../../examples/stdlib/fs/snippets.ts:stat}}
```

Folders:

```typescript
{{#include ../../examples/stdlib/fs/snippets.ts:dirs}}
```

Paths:

```typescript
{{#include ../../examples/stdlib/fs/snippets.ts:path-utils}}
```

## The folder of your source file

`import.meta.url` is the address of the source file, not of the program:

```typescript,no-test
import { dirname } from "node:path";
import { fileURLToPath } from "node:url";

const folder = dirname(fileURLToPath(import.meta.url));
```

A finished program usually runs on another computer, where that folder does not exist. Put the files
that it needs [inside the program](../cli/embedding.md), or look beside `process.execPath`.

## Differences from Node.js

- The callback form of `fs.writeFile` also accepts a stream or an iterable, which Node.js refuses.
- `readFileBuffer(path)` and `rmRecursive(path)` exist only in Perry. Prefer `readFileSync(path)`
  and `rmSync(path, { recursive: true })`, which also run on Node.js.
- On Windows, `fs.statfs` of a network share that does not exist gives `ENOENT`, where Node.js
  gives `UNKNOWN`, and `fs.fchmod` does nothing.
- An open file cannot be passed to another thread. See
  [Threads](../threading/overview.md#no-shared-mutable-state).
