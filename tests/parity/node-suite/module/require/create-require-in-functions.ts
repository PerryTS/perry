// Functions that load a builtin through `createRequire` when they are called.
import { createRequire } from "node:module";

const r = createRequire(import.meta.url);
function id() {
  return r("crypto").randomUUID();
}
function packed() {
  const zlib = r("zlib");
  return zlib.gunzipSync(zlib.gzipSync("text")).toString();
}
const servers = {
  http() {
    return r("http").createServer();
  },
  net() {
    return r("net").createServer();
  },
  tls() {
    return r("tls").createServer({});
  },
};
console.log(typeof id(), packed());
for (const [name, make] of Object.entries(servers)) console.log(name, typeof make().listen);
