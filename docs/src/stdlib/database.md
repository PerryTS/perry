# Databases

This page shows how a program talks to SQLite, PostgreSQL, MySQL, MongoDB and Redis. SQLite is part
of the program; for the others you need a server.

| Database | Import | Where it comes from |
|---|---|---|
| SQLite | `node:sqlite` | as in Node.js, nothing to install |
| SQLite | `better-sqlite3` | npm, with [a native addon](../packages/native-addons.md) |
| PostgreSQL | `pg` or `@perryts/postgres` | npm |
| MySQL | `mysql2/promise` or `@perryts/mysql` | npm |
| MongoDB | `mongodb` or `@perryts/mongodb` | npm |
| Redis | `ioredis` or `@perryts/redis` | npm |

Packages from npm are compiled into your program, see [npm packages](../packages/porting.md).

## SQLite

```typescript
{{#include ../../examples/stdlib/database/snippets.ts:sqlite}}
```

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
