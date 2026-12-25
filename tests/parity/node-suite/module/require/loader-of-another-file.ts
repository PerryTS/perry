// A loader that another file makes loads builtins with their functions.
import { make } from "./fixtures/makes-a-loader.ts";

const load = make(import.meta.url);
console.log(load("zlib").gunzipSync(load("zlib").gzipSync("text")).toString());
console.log(load("node:crypto").createHash("md5").update("a").digest("hex"));
console.log(typeof load("net").createServer().listen);
