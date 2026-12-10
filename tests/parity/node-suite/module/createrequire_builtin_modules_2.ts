// Regression test: `createRequire(...)(spec)` must resolve every implemented Node built-in module,
// not just a subset.
// #6644 (pi wall #3): `require('node:diagnostics_channel')` through `createRequire` threw
// `ERR_PERRY_UNSUPPORTED_CREATE_REQUIRE` — the module is implemented as a node_submodules spec
// (real pub/sub channel registry) but was missing from the `supported_require_builtin` allowlist ...
import { createRequire } from "node:module";
const require = createRequire(import.meta.url);

const dc1 = require("node:diagnostics_channel");
const dc2 = require("diagnostics_channel");
console.log("shapes:", typeof dc1.channel, typeof dc1.subscribe, typeof dc1.unsubscribe, typeof dc1.hasSubscribers, typeof dc1.tracingChannel);
console.log("fresh:", dc1.hasSubscribers("never-subscribed"));

const seen: string[] = [];
const onMsg = (message: any, name: string) => { seen.push(`${name}:${JSON.stringify(message)}`); };
dc1.subscribe("pi.test", onMsg);
console.log("subscribed:", dc2.hasSubscribers("pi.test"));
const ch = dc2.channel("pi.test");
console.log("channel.hasSubscribers:", ch.hasSubscribers);
ch.publish({ n: 1 });
dc1.channel("pi.test").publish({ n: 2 });
console.log("seen:", seen.join(" | "));
console.log("unsubscribe:", dc2.unsubscribe("pi.test", onMsg));
console.log("after:", dc1.hasSubscribers("pi.test"));

const tc = dc1.tracingChannel("pi.trace");
console.log("tracing:", typeof tc.traceSync, typeof tc.tracePromise, typeof tc.traceCallback, tc.hasSubscribers);

const path = require("node:path");
console.log("path:", typeof path.join, path.join("a", "b"));

const gbm = process.getBuiltinModule("node:diagnostics_channel");
console.log("getBuiltinModule:", typeof gbm.channel, gbm.hasSubscribers("z"));
