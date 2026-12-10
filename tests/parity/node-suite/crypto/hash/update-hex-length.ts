// #15738: `update(str, 'hex')` rejects odd-length hex before touching the
// state (node `validateEncoding`); even-length input decodes like
// `Buffer.from(str, 'hex')`, stopping at the first pair that is not hex.
// The stream `write`/`end` path does not validate, it only decodes.
import crypto from "node:crypto";

function run(label: string, f: () => string) {
  try {
    console.log(label, f());
  } catch (e: any) {
    console.log(label, e.name, e.code, e.message);
  }
}

const digest = (h: crypto.Hash | crypto.Hmac) => h.digest("hex").slice(0, 16);

run("hash odd", () => digest(crypto.createHash("sha256").update("abc", "hex")));
run("hmac odd", () => digest(crypto.createHmac("sha256", "k").update("abc", "hex")));
run("HEX odd", () => digest(crypto.createHash("sha256").update("abc", "HEX" as any)));
run("hash even", () => digest(crypto.createHash("sha256").update("ab", "hex")));
run("stops at non-hex", () => digest(crypto.createHash("sha256").update("abzzcd", "hex")));
run("same as ab", () => digest(crypto.createHash("sha256").update(Buffer.from("ab", "hex"))));
run("odd utf16 length", () => digest(crypto.createHash("sha256").update("abé", "hex")));
run("lone surrogate", () => digest(crypto.createHash("sha256").update(String.fromCharCode(0xd800), "hex")));
run("odd latin1", () => digest(crypto.createHash("sha256").update("abc", "latin1")));

const kept = crypto.createHash("sha256");
run("state kept", () => {
  try {
    kept.update("a", "hex");
  } catch {}
  return digest(kept.update("ab", "hex"));
});

if (typeof (crypto as any).createMac === "function") {
  const mac = (crypto as any).createMac("HMAC", Buffer.from("k"), { digest: "sha256" });
  run("mac odd", () => {
    mac.update("abc", "hex");
    return "no throw";
  });
}

const w = crypto.createHash("sha256");
w.on("data", (d: Buffer) => console.log("write odd", d.toString("hex").slice(0, 16)));
w.write("abc", "hex");
w.end();
