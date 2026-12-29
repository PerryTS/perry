# Databases

This page shows how a program talks to SQLite, PostgreSQL, MySQL, MongoDB and Redis. SQLite is part
of the program; for the others you need a server.

| Database | Import | Where it comes from |
|---|---|---|
| SQLite | `better-sqlite3` | Perry's own version, nothing to install |
| SQLite | `node:sqlite` | as in Node.js |
| PostgreSQL | `pg` or `@perryts/postgres` | npm |
| MySQL | `mysql2/promise` or `@perryts/mysql` | npm |
| MongoDB | `mongodb` or `@perryts/mongodb` | npm |
| Redis | `ioredis` or `@perryts/redis` | npm |

Packages from npm are compiled into your program, see [npm packages](../packages/porting.md).

## SQLite

```typescript
{{#include ../../examples/stdlib/database/snippets.ts:sqlite}}
```

### Options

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

Any other value, a boolean included, throws `TypeError` and the statement does
not run.

A named parameter starts with `@`, `:` or `$`, and takes its value from a plain
object whose keys leave the prefix out. An array gives one value to each `?`:

```js
db.prepare("INSERT INTO users VALUES (@name, @age)").run({ name: "Ada", age: 36 });
db.prepare("SELECT * FROM users WHERE name = ? AND age > ?").all(["Ada", 30]);
```

`db.transaction(fn)` returns a function that runs `fn` between `BEGIN` and
`COMMIT`, and rolls back when it throws. Its `deferred`, `immediate` and
`exclusive` versions choose the kind of transaction. Inside another
transaction it uses a savepoint. `fn` cannot be async:

```js
const addAll = db.transaction((users) => {
  for (const user of users) insert.run(user);
});
addAll.immediate(users);
```

`stmt.iterate()` reads one row at a time. Until the loop ends, a call that can
write to the database throws. `stmt.pluck()` returns only the first column,
`stmt.expand()` an object per table and `stmt.raw()` an array; each takes
`false` to turn it off. `stmt.bind()` sets the values of every later call.

`db.defaultSafeIntegers()` makes statements prepared later return `BigInt`, as
`stmt.safeIntegers()` does for one. `db.unsafeMode()` allows writes during an
iteration, and SQL that changes SQLite's own tables. Both take `false` to turn
them off.

`db.serialize()` returns the database as a `Buffer` with the content of a
database file. Write it to a file to open it: `new Database()` does not take a
`Buffer`. `db.loadExtension(path)` loads a compiled SQLite extension.

`db.function(name, options, fn)` adds a function to the SQL of a connection, and
`db.aggregate(name, { start, step, inverse, result })` an aggregate; with
`inverse` it is also a window function. What they throw leaves the call that ran
the SQL. They cannot use the same database: it is busy until they return.

```js
db.function("slug", { deterministic: true }, (text) => text.toLowerCase());
db.aggregate("total", { start: 0, step: (sum, value) => sum + value });
db.prepare("SELECT slug(name), total(age) FROM users GROUP BY name").all();
```

These methods of a database are not implemented, and a call throws `TypeError`:
`explain`, `backup` and `table`.

`PERRY_BS3_OWNER=1` while compiling chooses another version of the module, in which `Database` can be
extended by a class. It has only `prepare`, `exec` and `close`, and `run`, `get`, `all`, `columns`,
`raw` and `safeIntegers` on statements.

## PostgreSQL

```typescript
{{#include ../../examples/stdlib/database/snippets.ts:postgres}}
```

## MySQL

```typescript
{{#include ../../examples/stdlib/database/snippets.ts:mysql}}
```

## MongoDB

```typescript
{{#include ../../examples/stdlib/database/snippets.ts:mongodb}}
```

## Redis

```typescript
{{#include ../../examples/stdlib/database/snippets.ts:redis}}
```
