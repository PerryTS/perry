import * as crypto from "node:crypto";
import { Buffer } from "node:buffer";

function report(label: string, fn: () => unknown) {
  try {
    const value = fn();
    console.log(label, "ok", Buffer.isBuffer(value) ? value.toString("hex") : typeof value);
  } catch (err: any) {
    console.log(label, "err", err.name, err.code, err.message);
    console.log("  ", Object.keys(err).join(","), err.reason, err.library, JSON.stringify(err.opensslErrorStack));
  }
}

const key = Buffer.alloc(16, 1);
const iv = Buffer.alloc(16, 2);

function decipherAll(alg: string, k: Buffer, v: Buffer | null, data: Buffer, padding = true) {
  const d = crypto.createDecipheriv(alg, k, v);
  d.setAutoPadding(padding);
  return Buffer.concat([d.update(data), d.final()]);
}

const ct = (() => {
  const c = crypto.createCipheriv("aes-128-cbc", key, iv);
  return Buffer.concat([c.update("attack at dawn"), c.final()]);
})();

report("cbc-good", () => decipherAll("aes-128-cbc", key, iv, ct));
report("cbc-bad-padding", () => decipherAll("aes-128-cbc", key, iv, Buffer.alloc(16, 3)));
report("cbc-wrong-key", () => decipherAll("aes-128-cbc", Buffer.alloc(16, 9), iv, ct));
report("cbc-partial-block", () => decipherAll("aes-128-cbc", key, iv, Buffer.alloc(15, 3)));
report("cbc-empty", () => decipherAll("aes-128-cbc", key, iv, Buffer.alloc(0)));
report("cbc-nopad-partial", () => decipherAll("aes-128-cbc", key, iv, Buffer.alloc(15, 3), false));
report("cbc-nopad-empty", () => decipherAll("aes-128-cbc", key, iv, Buffer.alloc(0), false));
report("ecb-bad-padding", () => decipherAll("aes-256-ecb", Buffer.alloc(32, 1), null, Buffer.alloc(16, 3)));
report("final-hex-bad-padding", () => {
  const d = crypto.createDecipheriv("aes-128-cbc", key, iv);
  d.update(Buffer.alloc(16, 3));
  return d.final("hex");
});
report("cipher-nopad-partial", () => {
  const c = crypto.createCipheriv("aes-128-cbc", key, iv);
  c.setAutoPadding(false);
  c.update(Buffer.alloc(15, 3));
  return c.final();
});

const failed = crypto.createDecipheriv("aes-128-cbc", key, iv);
failed.update(Buffer.alloc(16, 3));
report("final-1", () => failed.final());
report("final-2", () => failed.final());

report("unknown-cipher", () => crypto.createDecipheriv("aes-999-cbc", key, iv));
report("bad-iv", () => crypto.createDecipheriv("aes-128-cbc", key, Buffer.alloc(15)));
report("bad-key", () => crypto.createDecipheriv("aes-128-cbc", Buffer.alloc(15), iv));
report("bad-key-and-iv", () => crypto.createCipheriv("aes-128-cbc", Buffer.alloc(15), Buffer.alloc(15)));
report("ecb-with-iv", () => crypto.createDecipheriv("aes-128-ecb", key, iv));

const kek = Buffer.alloc(16, 1);
const wrapIv = Buffer.from("a6a6a6a6a6a6a6a6", "hex");
const wrapped = (() => {
  const c = crypto.createCipheriv("id-aes128-wrap", kek, wrapIv);
  return Buffer.concat([c.update(Buffer.alloc(16, 5)), c.final()]);
})();
const unwrapBad = crypto.createDecipheriv("id-aes128-wrap", kek, wrapIv);
report("unwrap-bad-update", () => unwrapBad.update(Buffer.alloc(24, 3)));
report("unwrap-bad-final", () => unwrapBad.final());
const unwrapGood = crypto.createDecipheriv("id-aes128-wrap", kek, wrapIv);
report("unwrap-good-update", () => unwrapGood.update(wrapped));
report("unwrap-second-update", () => unwrapGood.update(wrapped));
report("unwrap-good-final", () => unwrapGood.final());
report("wrap-empty-final", () => crypto.createCipheriv("id-aes128-wrap", kek, wrapIv).final());

for (const [label, data] of [["stream-bad-padding", Buffer.alloc(16, 3)], ["stream-empty", Buffer.alloc(0)]] as const) {
  const d = crypto.createDecipheriv("aes-128-cbc", key, iv);
  d.on("error", (err: any) => {
    console.log(label, "err", err.code, Object.keys(err).join(","), err.reason, JSON.stringify(err.opensslErrorStack));
  });
  d.resume();
  d.end(data);
}
