// A member read off a module object that is held in a variable is there or
// not there as in Node.
import cryptoDefault, * as cryptoNs from "node:crypto";
import http2 from "node:http2";
import util from "node:util";
import perfHooks from "node:perf_hooks";
import v8 from "node:v8";

const present = (value: any) => (value ? "present" : "absent");
const uuid = (value: any) => (value ? value.length : 0);

const c = cryptoDefault as any;
const n = cryptoNs as any;
console.log(present(c.randomUUIDv7), uuid(c.randomUUIDv7()), uuid(n.randomUUIDv7()));

const h = http2 as any;
const http2Server = (value: any) => (value ? "present" : "absent");
console.log(http2Server(h.Server), "Server" in h);

const p = perfHooks as any;
const now = (value: any) => (value ? "present" : "absent");
const origin = (value: any) => (value ? "present" : "absent");
console.log(now(p.now), origin(p.timeOrigin), typeof p.performance.now(), typeof p.performance.timeOrigin);

const v = v8 as any;
for (const key of ["getCppHeapStatistics", "queryObjects", "isStringOneByteRepresentation", "startCpuProfile"]) {
  console.log(key, key in v, typeof v[key]);
}

const u = util as any;
const parseEnv = (value: any) => (value ? value("A=1").A : "absent");
const mimeType = (value: any) => (value ? new value("text/plain").essence : "absent");
console.log(parseEnv(u.parseEnv), mimeType(u.MIMEType));
for (const key of ["_errnoException", "_exceptionWithHostPort", "_extend", "MIMEParams", "MIMEType", "parseEnv"]) {
  console.log(key, key in u, typeof u[key]);
}
