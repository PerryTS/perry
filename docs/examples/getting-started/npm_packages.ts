// demonstrates: importing built-in stdlib npm packages (project-config.md)
// docs: docs/src/packages/porting.md
// platforms: macos, linux, windows
// requires: auto-optimize
// run: false

// Three common npm packages: fastify (HTTP server), mysql2 (db) and ioredis
// (Redis). With no `perry.compilePackages` entry, Perry compiles each installed
// package's real source to native code. They must be installed: the doc-tests
// job runs `npm ci` at the repo root, whose devDependencies list them.
//
// `// run: false` because each one needs a live external service (DB,
// Redis, network port) to actually do anything; the binary still has to
// link cleanly, which is the drift check we want.

import fastify from "fastify"
import mysql from "mysql2/promise"
import Redis from "ioredis"

const app = fastify({ logger: false })
const db = mysql.createPool({ host: "localhost", user: "root", database: "test" })
const redis = new Redis()

console.log(typeof app, typeof db, typeof redis)
