// hkdf() and hkdfSync() check the length and the digest before they derive.
import * as crypto from "node:crypto";

const show = (key: any) => {
  const bytes = Buffer.from(key);
  return `${bytes.length} bytes ${bytes.toString("hex").slice(0, 32)}`;
};
function attempt(label: string, run: () => unknown): void {
  try {
    console.log(label, run());
  } catch (error: any) {
    console.log(label, "threw", error.name, error.code, error.message);
  }
}
const derive = (digest: any, length: any) => show(crypto.hkdfSync(digest, "k", "s", "i", length));

const lengths: any[] = [-1, NaN, Infinity, 1.5, "8", null, undefined, {}, 8n, true, 0, 1, 8160, 8161];
for (const length of lengths) attempt(`length ${typeof length} ${String(length)}`, () => derive("sha256", length));

const named = (crypto as any)[["hkdf", "Sync"].join("")];
attempt("by name", () => show(named("sha256", "k", "s", "i", 8)));
attempt("by name too long", () => named("sha256", "k", "s", "i", 8161));

const digests: [string, number][] = [
  ["md5", 4080],
  ["sha1", 5100],
  ["sha224", 7140],
  ["SHA256", 8160],
  ["RSA-SHA256", 8160],
  ["sha384", 12240],
  ["sha512", 16320],
  ["sha512-256", 8160],
  ["RSA-SHA512/256", 8160],
  ["RSA-SHA1-2", 5100],
  ["ssl3-md5", 4080],
  ["ssl3-sha1", 5100],
];
for (const [digest, longest] of digests) {
  attempt(digest, () => derive(digest, longest));
  attempt(`${digest} too long`, () => derive(digest, longest + 1));
}
for (const digest of ["RSA-SHA512/256", "ssl3-md5"]) {
  attempt(`pbkdf2 ${digest}`, () => show(crypto.pbkdf2Sync("k", "s", 1, 8, digest)));
}
for (const digest of ["nope", "", "m-d5"]) {
  attempt(`digest ${JSON.stringify(digest)}`, () => derive(digest, 8));
  attempt(`digest ${JSON.stringify(digest)} and a long key`, () => derive(digest, 99999));
  attempt(`digest ${JSON.stringify(digest)} and a bad length`, () => derive(digest, -1));
}

const callback = (label: string, done: () => void) => (error: any, key: any) => {
  console.log("callback", label, error ? `${error.name} ${error.code} ${error.message} ${key}` : show(key));
  done();
};
const jobs: [any, any][] = [["sha256", -1], ["sha256", "8"], ["sha256", 8161], ["nope", 8], ["sha256", 0], ["sha512", 8]];
for (const [digest, length] of jobs) {
  await new Promise<void>((done) => {
    const label = `${digest} ${JSON.stringify(length)}`;
    try {
      console.log("returned", crypto.hkdf(digest, "k", "s", "i", length, callback(label, done)));
    } catch (error: any) {
      console.log("threw", label, error.name, error.code, error.message);
      done();
    }
  });
}
attempt("no callback", () => crypto.hkdf("sha256", "k", "s", "i", 8, undefined as any));
attempt("a bad length and no callback", () => crypto.hkdf("sha256", "k", "s", "i", -1, undefined as any));
attempt("a long key and no callback", () => crypto.hkdf("sha256", "k", "s", "i", 8161, undefined as any));
attempt("an unknown digest and no callback", () => crypto.hkdf("nope", "k", "s", "i", 8, undefined as any));
