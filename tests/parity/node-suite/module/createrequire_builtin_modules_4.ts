// Regression test: `createRequire(...)(spec)` must resolve every implemented Node built-in module,
// not just a subset.
// #6651 (pi wall #5): `require('node:v8')` through `createRequire` threw
// `ERR_PERRY_UNSUPPORTED_CREATE_REQUIRE` — `v8` has a full native module (`node_v8.rs`, nm dispatch
// bucket, static-import support) but was missing from BOTH runtime dynamic allowlists. The pi ...
import { createRequire } from "node:module";
const require = createRequire(import.meta.url);

const v8a = require("node:v8");
const v8b = require("v8");
console.log("serialize:", typeof v8a.serialize, typeof v8b.deserialize);
const round = v8b.deserialize(v8a.serialize({ pi: 5, arr: [1, 2, 3] }));
console.log("roundtrip:", JSON.stringify(round));
console.log("getBuiltinModule:", typeof process.getBuiltinModule("node:v8").serialize);
