// A builtin loaded through a loader of another file has its functions.
import { builtin, imported, load, Loader, required } from "./fixtures/exported-loaders.ts";

const md5 = (crypto: any) => crypto.createHash("md5").update("a").digest("hex");
const twice = (zlib: any) => zlib.gunzipSync(zlib.gzipSync("text")).toString();

console.log(md5(builtin("crypto")), twice(builtin("node:zlib")));
console.log(md5(required("node:crypto")), twice(required("zlib")));
console.log(md5(load("crypto")), twice(load("zlib")));
console.log(md5(new Loader().get("crypto")), twice(new Loader().get("zlib")));
console.log(md5(await imported("node:crypto")), twice(await imported("zlib")));
