// Regression test: `createRequire(...)(spec)` must resolve every implemented Node built-in module,
// not just a subset.
import { createRequire } from "module";
const require = createRequire(import.meta.url);
const tls = require("tls");
console.log("tls:", typeof tls, typeof tls.createSecureContext === "function");
console.log("dgram:", typeof require("dgram"));
console.log("vm:", typeof require("vm"));
console.log("domain:", typeof require("domain"));
console.log("ok");
