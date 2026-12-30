// The third argument of `crypto.hash()`: an encoding or an options object.
import crypto from "node:crypto";

const hash: any = crypto.hash;
function show(label: string, run: () => unknown) {
  try {
    const value = run();
    console.log(label, typeof value === "string" ? JSON.stringify(value) : value);
  } catch (error: any) {
    console.log(label, error.name, error.code, JSON.stringify(error.message));
  }
}

const texts = ["hex", "HEX", "base64url", "Latin1", "Buffer", "", "nope", "a\ud800b"];
for (const text of texts) {
  show(JSON.stringify(text), () => hash("sha1", "a", text));
  show(`option ${JSON.stringify(text)}`, () => hash("sha1", "a", { outputEncoding: text }));
}
const others = [undefined, null, 5, true, 1n, Symbol("s"), [], () => 1, {}, Buffer.from("hex")];
others.forEach((other, index) => show(`other ${index}`, () => hash("sha1", "a", other)));
for (const outputEncoding of [undefined, null, 5, {}]) show("encoding", () => hash("sha1", "a", { outputEncoding }));
for (const outputLength of [undefined, 20, -1, 1.5, null, "5"]) show("length", () => hash("sha1", "a", { outputLength }));
show("both", () => hash("sha1", "a", { outputEncoding: "nope", outputLength: -1 }));

// A name written in the call is checked like one that is computed.
show("literal unknown", () => hash("sha1", "a", "nope"));
show("literal empty", () => hash("sha1", "a", ""));
show("literal HEX", () => hash("sha1", "a", "HEX"));
show("literal base64", () => hash("sha1", "a", "base64"));
show("literal buffer", () => hash("sha1", "a", "buffer"));

// The arguments are checked in order, before the algorithm is looked up.
show("data", () => hash("sha1", 5, "nope"));
show("algorithm", () => hash("no such digest", "a", "nope"));
const reads: string[] = [];
const options = {
  get outputEncoding() {
    reads.push("encoding");
    return "hex";
  },
  get outputLength() {
    reads.push("length");
    return 4;
  },
};
show("getters", () => hash("shake128", "a", options));
console.log(reads.join());
