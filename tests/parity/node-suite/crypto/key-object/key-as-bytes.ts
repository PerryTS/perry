// A key object is neither text nor bytes: every API that reads its input as
// bytes refuses it. Only the key of an HKDF may be one, and a secret one.
import * as crypto from "node:crypto";
import * as fs from "node:fs";
import { hkdfSync, pbkdf2Sync } from "node:crypto";
import { PassThrough, Writable } from "node:stream";

const c: any = crypto;
const { publicKey, privateKey } = crypto.generateKeyPairSync("ec", { namedCurve: "prime256v1" });
const secret = crypto.createSecretKey(Buffer.from("key"));
const cb = () => {};

function show(label: string, run: () => any) {
  try {
    const r = run();
    console.log(label, r instanceof ArrayBuffer || Buffer.isBuffer(r) ? Buffer.from(r as any).toString("hex") : typeof r);
  } catch (err: any) {
    console.log(label, "throws", err.name, err.code, err.message);
  }
}

const inputs: [string, any][] = [
  ["public", publicKey], ["private", privateKey], ["secret", secret],
  ["number", 5], ["boolean", true], ["null", null], ["undefined", undefined], ["object", {}],
  ["string", "text"], ["buffer", Buffer.from("text")], ["array buffer", new Uint8Array([1, 2]).buffer],
  ["uint16", new Uint16Array([1, 2])], ["data view", new DataView(new ArrayBuffer(2))],
];
const byValue = { hkdf: c.hkdf, hkdfSync: c.hkdfSync, pbkdf2: c.pbkdf2, pbkdf2Sync: c.pbkdf2Sync };
for (const [name, k] of inputs) {
  show(`hkdfSync ikm ${name}`, () => crypto.hkdfSync("sha256", k, "s", "i", 8));
  show(`hkdfSync salt ${name}`, () => crypto.hkdfSync("sha256", "k", k, "i", 8));
  show(`hkdfSync info ${name}`, () => crypto.hkdfSync("sha256", "k", "s", k, 8));
  show(`hkdfSync named ${name}`, () => hkdfSync("sha256", k, "s", "i", 8));
  show(`hkdfSync value ${name}`, () => byValue.hkdfSync("sha256", k, "s", "i", 8));
  show(`hkdf ${name}`, () => crypto.hkdf("sha256", k, "s", "i", 8, cb));
  show(`hkdf value ${name}`, () => byValue.hkdf("sha256", "k", k, "i", 8, cb));
  show(`pbkdf2Sync password ${name}`, () => crypto.pbkdf2Sync(k, "s", 1, 8, "sha256"));
  show(`pbkdf2Sync salt ${name}`, () => crypto.pbkdf2Sync("p", k, 1, 8, "sha256"));
  show(`pbkdf2Sync named ${name}`, () => pbkdf2Sync(k, "s", 1, 8, "sha256"));
  show(`pbkdf2Sync value ${name}`, () => byValue.pbkdf2Sync(k, "s", 1, 8, "sha256"));
  show(`pbkdf2 ${name}`, () => crypto.pbkdf2(k, "s", 1, 8, "sha256", cb));
  show(`pbkdf2 value ${name}`, () => byValue.pbkdf2("p", k, 1, 8, "sha256", cb));
}

const streams: [string, () => any][] = [
  ["hash", () => crypto.createHash("sha256")],
  ["hmac", () => crypto.createHmac("sha256", "k")],
  ["mac", () => c.createMac("hmac", Buffer.from("k"), { digest: "sha256" })],
  ["cipher", () => crypto.createCipheriv("aes-128-ecb", Buffer.alloc(16), null)],
  ["sign", () => crypto.createSign("sha256")],
  ["verify", () => crypto.createVerify("sha256")],
  ["pass-through", () => new PassThrough()],
  ["file", () => fs.createWriteStream("/dev/null")],
];
for (const [name, k] of inputs.slice(0, 3)) {
  for (const [kind, make] of streams) {
    show(`${kind} write ${name}`, () => make().write(k));
    show(`${kind} end ${name}`, () => make().end(k));
  }
  show(`stdout write ${name}`, () => process.stdout.write(k));
  show(`stderr write ${name}`, () => process.stderr.write(k));
  show(`object mode write ${name}`, () => new Writable({ objectMode: true, write(_c, _e, done) { done(); } }).write(k));
  show(`sign data ${name}`, () => crypto.sign("sha256", k, privateKey));
  show(`verify data ${name}`, () => crypto.verify("sha256", k, publicKey, Buffer.alloc(3)));
  show(`verify signature ${name}`, () => crypto.verify("sha256", Buffer.from("x"), publicKey, k));
}

// The first bad argument, in Node's order, names the error.
show("pbkdf2Sync digest first", () => crypto.pbkdf2Sync(publicKey as any, "s", 0, -1, 5 as any));
show("pbkdf2Sync password next", () => crypto.pbkdf2Sync(publicKey as any, 5 as any, 0, -1, "nope"));
show("pbkdf2Sync iterations next", () => crypto.pbkdf2Sync("p", "s", 0, -1, "nope"));
show("pbkdf2 password", () => crypto.pbkdf2(publicKey as any, "s", 0, 8, "nope", cb));
show("pbkdf2 iterations", () => crypto.pbkdf2("p", "s", 0, 8, "sha256", cb));
show("hkdfSync digest first", () => crypto.hkdfSync(5 as any, publicKey as any, 5 as any, 5 as any, 8));
show("hkdfSync ikm next", () => crypto.hkdfSync("sha256", publicKey as any, 5 as any, 5 as any, 8));
