import crypto from "node:crypto";
import { Transform } from "node:stream";

const key = Buffer.alloc(32, 7);
const key16 = Buffer.alloc(16, 3);
function report(label: string, fn: () => unknown) {
  try {
    console.log(label, fn());
  } catch (e: any) {
    console.log(label, "throw", e.name, e.code, e.message);
  }
}

console.log("shape:", typeof crypto.createMac, crypto.createMac.length, typeof crypto.getMacs);
const macs = crypto.getMacs();
console.log("getMacs:", macs.join(","), macs !== crypto.getMacs(), macs.every((n) => n === n.toLowerCase()));

// Every family through its node option names, against the matching Hmac.
report("hmac", () => crypto.createMac("HMAC", key, { digest: "SHA256" }).update("abc").final("hex"));
report("hmac = createHmac", () =>
  crypto.createMac("hmac", key, { digest: "sha256" }).update("abc").final("hex") ===
    crypto.createHmac("sha256", key).update("abc").digest("hex"));
report("cmac", () => crypto.createMac("CMAC", key16, { cipher: "AES-128-CBC" }).update("abc").final("hex"));
report("gmac", () =>
  crypto.createMac("GMAC", key16, { cipher: "AES-128-GCM", iv: Buffer.alloc(12) }).update("abc").final("base64"));
report("kmac128", () =>
  crypto.createMac("KMAC128", key, { customization: Buffer.from("c"), outputLength: 16 }).update("abc").final("hex"));
report("kmac-256", () => crypto.createMac("KMAC-256", key).update("abc").final("hex"));
report("blake2bmac", () =>
  crypto.createMac("BLAKE2BMAC", key, { outputLength: 32, salt: Buffer.alloc(16, 1) }).update("abc").final("hex"));
report("blake2smac", () => crypto.createMac("BLAKE2SMAC", key).update("abc").final("hex"));
report("poly1305", () => crypto.createMac("Poly1305", key).update("abc").final("hex"));
report("siphash", () => crypto.createMac("SipHash", key16, { outputLength: 8 }).update("abc").final("hex"));

// Inputs: chained updates with encodings, every buffer source as key and data.
report("chain", () =>
  crypto.createMac("hmac", key, { digest: "sha1" }).update(Buffer.from("x")).update("79", "hex").final());
report("arraybuffer key", () =>
  crypto.createMac("hmac", key.buffer.slice(key.byteOffset, key.byteOffset + 32), { digest: "sha256" }).final("hex"));
report("u16 key", () =>
  crypto.createMac("hmac", new Uint16Array(16).fill(0x0707), { digest: "sha256" }).final("hex"));
report("secret KeyObject", () =>
  crypto.createMac("hmac", crypto.createSecretKey(key), { digest: "sha256" }).update("abc").final("hex"));
report("dataview data", () =>
  crypto.createMac("hmac", key, { digest: "sha256" }).update(new DataView(new ArrayBuffer(3))).final("base64url"));
report("empty", () => crypto.createMac("hmac", key, { digest: "sha256" }).final().length);
report("zero output", () => crypto.createMac("kmac128", key, { outputLength: 0 }).final().length);
report("undefined option", () =>
  crypto.createMac("hmac", key, { digest: "sha256", customization: undefined }).final("hex").length);

// Encodings are validated before the context changes; a byte view ignores one.
const hmac = () => crypto.createMac("hmac", key, { digest: "sha256" });
report("inputEncoding latin1", () => hmac().update("abc", "latin1").final("hex"));
report("inputEncoding utf16le", () => hmac().update("abc", "utf16le").final("hex"));
report("inputEncoding on bytes", () => hmac().update(Buffer.from("abc"), "nope" as any).final("hex"));
report("inputEncoding unknown", () => hmac().update("abc", "nope" as any));
report("inputEncoding type", () => hmac().update("abc", 1 as any));
report("outputEncoding buffer", () => hmac().final("buffer" as any).length);
report("outputEncoding utf16le", () => {
  const tag = hmac().final("utf16le");
  return [tag.length, tag === Buffer.from(hmac().final()).toString("utf16le")].join(" ");
});
report("outputEncoding unknown", () => hmac().final("nope" as any));
report("outputEncoding type", () => hmac().final(1 as any));
report("retry after bad outputEncoding", () => {
  const mac = hmac();
  try {
    mac.final("nope" as any);
  } catch (_e) {}
  return mac.final("hex");
});

// Finalization.
report("final twice", () => {
  const mac = crypto.createMac("hmac", key, { digest: "sha256" });
  mac.final();
  return mac.final();
});
report("update after final", () => {
  const mac = crypto.createMac("hmac", key, { digest: "sha256" });
  mac.final();
  return mac.update("a");
});

// Validation, in node's order.
report("algorithm type", () => crypto.createMac(1 as any, key));
report("algorithm empty", () => crypto.createMac("", key));
try {
  crypto.createMac("hm\0ac", key);
} catch (e: any) {
  console.log("algorithm NUL throw", e.name, e.code);
}
report("key type", () => crypto.createMac("nope", 1 as any));
report("key string", () => crypto.createMac("hmac", "abc" as any, { digest: "sha256" }));
const pair = crypto.generateKeyPairSync("ed25519");
report("private KeyObject key", () => crypto.createMac("hmac", pair.privateKey as any, { digest: "sha256" }));
report("public KeyObject key", () => crypto.createMac("hmac", pair.publicKey as any, { digest: "sha256" }));
report("options type", () => crypto.createMac("nope", key, 1 as any));
report("digest type", () => crypto.createMac("nope", key, { digest: 1 as any }));
report("iv type", () => crypto.createMac("GMAC", key16, { cipher: "AES-128-GCM", iv: "x" as any }));
report("outputLength type", () => crypto.createMac("hmac", key, { digest: "sha256", outputLength: "1" as any }));
report("outputLength range", () => crypto.createMac("kmac128", key, { outputLength: 2 ** 32 }));
report("outputLength integer", () => crypto.createMac("kmac128", key, { outputLength: 1.5 }));
report("unknown MAC", () => crypto.createMac("nope", key));
report("digest empty", () => crypto.createMac("hmac", key, { digest: "" }));
report("cipher empty", () => crypto.createMac("cmac", key16, { cipher: "" }));
try {
  crypto.createMac("hmac", key, { digest: "sha256\0x" });
} catch (e: any) {
  console.log("digest NUL throw", e.name, e.code);
}
report("unsupported option", () => crypto.createMac("Poly1305", key, { digest: "sha256" }));
report("unsupported cipher", () => crypto.createMac("hmac", key, { digest: "sha256", cipher: "aes-128-cbc" }));
report("missing digest", () => crypto.createMac("HMAC", key));
report("missing cipher", () => crypto.createMac("CMAC", key16));
report("missing iv", () => crypto.createMac("GMAC", key16, { cipher: "AES-128-GCM" }));
report("empty iv", () => crypto.createMac("GMAC", key16, { cipher: "AES-128-GCM", iv: Buffer.alloc(0) }));
report("unknown digest", () => crypto.createMac("hmac", key, { digest: "nope" }));
report("wrong cipher mode", () => crypto.createMac("CMAC", key16, { cipher: "AES-128-GCM" }));
report("wrong key length", () => crypto.createMac("Poly1305", key16));
report("not honored", () => crypto.createMac("SipHash", key16, { outputLength: 0 }));

// The stream side: one tag on the readable side when the writable side ends.
const mac = crypto.createMac("hmac", key, { digest: "sha256" });
console.log("stream:", mac.constructor.name, mac instanceof Transform, Object.keys(mac).join(","),
  typeof mac.write, typeof mac.pipe);
mac.on("data", (tag: Buffer) => console.log("stream data", tag.toString("hex")));
mac.on("end", () => {
  console.log("stream end");
  const encoded = crypto.createMac("hmac", key, { digest: "sha256" });
  encoded.setEncoding("utf16le");
  encoded.on("data", (tag: string) => console.log("stream utf16le", tag.length,
    tag === crypto.createMac("hmac", key, { digest: "sha256" }).update("abc").final("utf16le")));
  encoded.end("abc");
});
mac.write("ab");
mac.end("c");

setTimeout(() => {
  const finished = crypto.createMac("hmac", key, { digest: "sha256" });
  finished.final();
  finished.on("error", (e: any) => console.log("write after final error", e.code, e.message));
  finished.on("close", () => console.log("close after error"));
  console.log("write after final:", finished.write("x"));
}, 10);
