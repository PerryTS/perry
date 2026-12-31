// Only a loader used as a value reaches the Buffers of this program: they
// still have the methods of `Buffer.prototype`.
import * as M from "node:module";

const load: any = (M as any).createRequire(import.meta.url);
const zlib = load(process.argv[2] ?? "node:zlib");
const bytes = zlib.gunzipSync(zlib.gzipSync("text"));
console.log(String(bytes), `${bytes}`, bytes + "");
console.log(typeof Reflect.get(bytes, "readInt8"), Reflect.get(bytes, "toString").call(bytes, "hex"));
