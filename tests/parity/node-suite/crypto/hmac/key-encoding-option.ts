import * as crypto from "node:crypto";

// `options.encoding` is the encoding of a string key.
const digest = (key: any, options?: any) =>
  crypto.createHmac("sha256", key, options).update("message").digest("hex");
const show = (label: string, run: () => any) => {
  try {
    console.log(label, run());
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
};

console.log(
  "known latin1:",
  digest("\u00e9", { encoding: "latin1" }) ===
    "693fe5dd793dfc353054ccf6556ad36dc690ba72d29d256c4642b29786d0a5b8",
);
for (const key of ["\u00e9", "a\ud800b", "\u{1F600}", "6b6579", "6b657"]) {
  show("default:", () => digest(key));
  for (const encoding of ["utf8", "latin1", "ascii", "utf16le", "HEX", "base64", "buffer", "", undefined, null]) {
    show(`${encoding}:`, () => digest(key, { encoding }));
  }
}

// Every way to reach the constructor.
show("literal:", () =>
  crypto.createHmac("sha256", "6b6579", { encoding: "hex" }).update("x").digest("hex"));
show("object:", () => {
  const hmac: any = crypto.createHmac("md5", "6b6579", { encoding: "hex" } as any);
  hmac.update("x");
  return hmac.digest("hex");
});
const method: string = "createHmac";
show("by name:", () =>
  (crypto as any)[method]("md5", "6b6579", { encoding: "hex" }).update("x").digest("hex"));

// The encoding does not apply to a key that is no string.
const bytes = new Uint8Array([0x36, 0x62, 0xff]);
for (const key of [Buffer.from(bytes), bytes, new DataView(bytes.buffer), bytes.buffer, crypto.createSecretKey(bytes)]) {
  console.log("bytes:", ["hex", "latin1", "nope"].map((encoding) => digest(key, { encoding }) === digest(bytes)));
}
for (const options of [null, undefined, 5, "hex", [], { highWaterMark: 4 }] as any[]) {
  show("other options:", () => digest("6b6579", options));
}

let reads = 0;
digest("6b", { get encoding() { reads++; return "hex"; } });
console.log("encoding reads:", reads);

for (const encoding of ["nope", 5, true, {}, ["hex"]] as any[]) {
  show("invalid:", () => digest("key", { encoding }));
}
// The options are checked between the algorithm and the key.
show("order:", () => (crypto as any).createHmac(5, 5, { encoding: 5 }).update("x").digest("hex"));
show("order:", () => (crypto as any).createHmac("md5", 5, { encoding: 5 }).update("x").digest("hex"));
show("order:", () => (crypto as any).createHmac("md5", 5, { encoding: "nope" }).update("x").digest("hex"));
show("order:", () => (crypto as any).createHmac("nope", "k", { encoding: "nope" }).update("x").digest("hex"));

// The object is created, options and all, before the data is evaluated.
let log: string[] = [];
const say = (name: string, value: any) => (log.push(name), value);
const ordered = (label: string, run: () => any) => {
  log = [];
  show(label, run);
  console.log("  evaluated:", log.join());
};
ordered("unknown algorithm:", () =>
  crypto.createHmac("nope", "k", {}).update(say("data", "d")).digest(say("encoding", "hex") as any));
ordered("invalid key:", () =>
  crypto.createHmac("sha1", 5 as any, {}).update(say("data", "d")).digest("hex"));
ordered("getter:", () =>
  crypto.createHmac("sha1", "00ff", { get encoding() { return say("get", "hex"); } })
    .update(say("data", "d")).digest("hex"));
const late: any = { encoding: undefined };
ordered("options changed by the data:", () =>
  crypto.createHmac("sha1", "00ff", late).update((late.encoding = "hex", "x")).digest("hex"));
const lateKey = Buffer.from("key");
ordered("key changed by the data:", () =>
  crypto.createHmac("sha1", lateKey, {}).update((lateKey[0] = 1, "x")).digest("hex"));
ordered("two updates:", () =>
  crypto.createHmac("nope", "k", {}).update(say("a", "a")).update(say("b", "b")).digest("hex"));
ordered("fourth argument:", () =>
  (crypto as any).createHmac("sha1", "k", {}, say("fourth", 1)).update("x").digest("hex"));
ordered("throwing getter:", () =>
  crypto.createHmac("nope", 5 as any, { get encoding(): any { throw new Error("getter"); } }));

// The options are kept as `_options`.
const kept: any = { encoding: "hex", n: 1 };
const keeper: any = crypto.createHmac("sha1", "00ff", kept);
if (keeper._options) keeper._options.n = 2;
console.log("_options:", keeper._options === kept, kept.n);
const optionsOf = (options?: any) => (crypto.createHmac("sha1", "k", options) as any)._options;
console.log("_options:", optionsOf({ n: 7 })?.n, optionsOf(), (crypto.createHmac("sha1", "k") as any)._options);
