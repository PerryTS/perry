// A builtin that `process.getBuiltinModule` names without the `node:` prefix
// has its functions.
const { randomUUID, createHash } = process.getBuiltinModule("crypto");
const gzipSync = process.getBuiltinModule("zlib").gzipSync;
const http = process.getBuiltinModule?.("http");
const { createServer } = process.getBuiltinModule("net");
function secure() {
  return process.getBuiltinModule("tls").createServer({});
}

console.log(typeof randomUUID(), createHash("md5").update("a").digest("hex"));
console.log(gzipSync("text").subarray(0, 2).toString("hex"));
console.log(typeof http.createServer().listen);
console.log(typeof createServer().listen);
console.log(typeof secure().listen);
