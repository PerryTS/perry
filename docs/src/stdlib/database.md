# Databases

Perry natively implements clients for MySQL, PostgreSQL, SQLite, MongoDB, and Redis.

## MySQL

```typescript
{{#include ../../examples/stdlib/database/snippets.ts:mysql}}
```

## PostgreSQL

```typescript
{{#include ../../examples/stdlib/database/snippets.ts:postgres}}
```

## SQLite

```typescript
{{#include ../../examples/stdlib/database/snippets.ts:sqlite}}
```

The CommonJS export of `better-sqlite3` is its database constructor. Its local
binding does not need to be named `Database`:

```js
const Better = require("better-sqlite3");
const db = new Better(":memory:");
db.close();
```

### Opening a better-sqlite3 database

`new Database(filename, options)` checks its options as `better-sqlite3` does,
and throws when the database cannot be opened as asked.

| Option | In Perry |
| --- | --- |
| `readonly` | A write throws `SqliteError` with `SQLITE_READONLY` |
| `fileMustExist` | A missing file throws `SQLITE_CANTOPEN` and is not created |
| `timeout` | Milliseconds to wait for a lock; 5000 by default |
| `verbose` | Called with each SQL string before it runs |
| `nativeBinding` | Throws `TypeError`: Perry has its own SQLite |

A filename must be a string. A `Buffer` or a file descriptor throws.
`db.name`, `db.open`, `db.inTransaction`, `db.memory` and `db.readonly` stay
readable after `db.close()`.

`db.pragma(source)` returns the rows, and `db.pragma(source, { simple: true })`
the first column of the first row:

```js
db.pragma("journal_mode = WAL");
const version = db.pragma("user_version", { simple: true });
```

Values keep their type, as in `better-sqlite3`:

| JavaScript | SQLite |
| --- | --- |
| number, also a whole one | `REAL`; SQLite stores `NaN` as `NULL` |
| `BigInt` | `INTEGER`; one that does not fit in 64 signed bits throws `RangeError` |
| string | `TEXT` |
| `Buffer`, typed array | `BLOB` |
| `null`, `undefined` | `NULL` |

The column's declared type then applies, so 5 is stored as an integer in an
`INTEGER` column. A `BLOB` is read as a `Buffer`, and an `INTEGER` as a number,
or as a `BigInt` after `stmt.safeIntegers()`.

These methods are not implemented, and a call throws `TypeError`:
`transaction`, `explain`, `backup`, `serialize`, `function`, `aggregate`,
`table`, `loadExtension`, `defaultSafeIntegers` and `unsafeMode` on a database;
`iterate`, `bind`, `pluck` and `expand` on a statement. For a transaction, use
`db.exec("BEGIN")` and `db.exec("COMMIT")`.

### Experimental better-sqlite3 classes

Set `PERRY_BS3_OWNER=1` when running `perry compile` to use the stdlib classes
throughout that program. The default import and CommonJS export share a
constructor. Instances support subclassing, ordinary method overrides and
the named `SqliteError` export. Each call to `prepare` creates a separate
SQLite statement. Reuse that object for repeated queries.

This opt-in path implements `prepare`, `exec` and `close` on databases and
`run`, `get`, `all`, `columns`, `raw` and `safeIntegers` on statements.
The default remains the typed extension. The setting leaves `node:sqlite`
and `bun:sqlite` unchanged.

### better-sqlite3 statement reuse

The legacy stdlib better-sqlite3 provider uses the connection-owned rusqlite statement
cache for SQL validation and `run`, `get`, and `all`. The default capacity is
16 compiled statements per connection. SQL whose Rust whitespace trimming
would remove more than SQLite's ASCII whitespace is prepared uncached with
its original bytes, preserving SQLite validation and Unicode identifiers
(including trailing Unicode inside aliases or comments). Such SQL does not
promise compilation reuse. SQL handles retain their own raw-mode
flag and bind parameters separately on every call. Returning a statement to
the cache clears its bindings. Closing the connection drops its cache.

Reuse is bounded, not a permanent compiled statement per JavaScript handle.
Eviction, schema changes, and overlapping statement leases can require a new
compilation. SQLite recompiles changed schemas when stepping; result column
names and counts are read after that step, including empty query completion.
Metadata-only `columns()` reads use a fresh preparation without executing SQL.
These guarantees describe compilation reuse, not a measured latency speedup.

`run()` accepts statement shapes whose results are not used: a row-returning
statement such as `INSERT ... RETURNING` is stepped to completion, its rows are
discarded, and the reported change count comes from the connection. A step
error makes the call fail instead of reporting a completed run, and `get()` /
`all()` fail rather than returning the rows read before the error.

For a prepared statement, `reader` means the SQL has result columns, even if
a query returns no rows. It is independent of `readonly`: an
`INSERT ... RETURNING` statement has `reader === true` and `readonly === false`.
Reading either property does not execute the statement.

## MongoDB

`mongodb` has no native binding: `import { MongoClient } from "mongodb"`
compiles the real npm `mongodb` driver (and `bson`) from source, so the whole
driver API — cursors, `bulkWrite`, sessions and transactions, change streams —
behaves as it does on Node.

```typescript
{{#include ../../examples/stdlib/database/snippets.ts:mongodb}}
```

## Redis

```typescript
{{#include ../../examples/stdlib/database/snippets.ts:redis}}
```

## Next Steps

- [Cryptography](crypto.md)
- [Overview](overview.md) — All stdlib modules
