import * as crypto from "node:crypto";
import { hash } from "node:crypto";

// The third argument of the one-shot `hash()` is a name or an options object,
// whatever way the function is reached. `Hash.digest()` takes only a name.

function show(label: string, run: () => any) {
  try {
    const out = run();
    console.log(label, Buffer.isBuffer(out) ? `Buffer ${out.toString("hex")}` : `${typeof out} ${out}`);
  } catch (error: any) {
    console.log(label, error.name, error.code);
  }
}

const options: any = { outputEncoding: "base64" };
const name: any = "base64";
const missing: any = undefined;

show("named base64", () => hash("sha256", "abc", { outputEncoding: "base64" }));
show("named variable", () => hash("sha256", "abc", options));
show("named empty", () => hash("sha256", "abc", {}));
show("named buffer", () => hash("sha256", "abc", { outputEncoding: "buffer" }));
show("named length", () => hash("shake128", "abc", { outputLength: 8 }));
show("named both", () => hash("shake256", "abc", { outputLength: 40, outputEncoding: "base64" }));
show("named bad length", () => hash("shake128", "abc", { outputLength: "x" } as any));
show("named undefined", () => hash("sha1", "abc", missing));
show("named name variable", () => hash("sha1", "abc", name));
show("named name", () => hash("sha1", "abc", "base64"));
show("named default", () => hash("sha1", Buffer.from("abc")));
show("namespace base64", () => crypto.hash("sha256", "abc", { outputEncoding: "base64" }));
show("namespace length", () => crypto.hash("shake128", "abc", { outputLength: 8 }));
show("digest options", () => crypto.createHash("sha256").update("abc").digest(options));

// The algorithm is checked whatever expression the third argument is.
show("object algorithm", () => hash({} as any, "a", "hex"));
show("object algorithm, name variable", () => hash({} as any, "a", name));
show("number algorithm, name variable", () => hash(5 as any, "a", name));
show("undefined algorithm, options", () => hash(undefined as any, "a", options));
show("unknown algorithm, options", () => hash("nope", "a", options));
show("number data, options", () => hash("sha1", 5 as any, options));
show("undefined data, options", () => hash("sha1", undefined as any, options));
show("object data, options", () => hash("sha1", {} as any, options));
show("null data, name variable", () => hash("sha1", null as any, name));
