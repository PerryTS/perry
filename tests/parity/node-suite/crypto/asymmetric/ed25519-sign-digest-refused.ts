// An Ed25519 key signs the message itself, so naming a digest is an error:
// a digest OpenSSL knows fails as `invalid digest`, any other name as
// ERR_CRYPTO_INVALID_DIGEST. No algorithm (null or undefined) signs (#17156).
import * as crypto from "node:crypto";
import { Buffer } from "node:buffer";

const pair = crypto.generateKeyPairSync("ed25519");
const data = Buffer.from("ed25519 digest refusal");
const signature = crypto.sign(null, data, pair.privateKey);

function attempt(label: string, run: () => unknown): void {
  try {
    const value = run();
    console.log(label, "ok", Buffer.isBuffer(value) ? `buffer ${value.length}` : value);
  } catch (error: any) {
    console.log(label, "threw", error.name, error.code, error.message);
  }
}

attempt("sign null", () => crypto.sign(null, data, pair.privateKey));
attempt("sign undefined", () => crypto.sign(undefined as any, data, pair.privateKey));
attempt("sign sha256", () => crypto.sign("sha256", data, pair.privateKey));
attempt("sign SHA512", () => crypto.sign("SHA512", data, pair.privateKey));
// Digests OpenSSL resolves, whether or not Perry can sign with them.
for (const name of ["md5", "RSA-MD5", "sha3-256", "SHA2-256", "sha512-256", "ripemd160", "blake2b512", "sha-1", "sm3"]) {
  attempt(`sign ${name}`, () => crypto.sign(name, data, pair.privateKey));
}
attempt("sign unknown", () => crypto.sign("nope", data, pair.privateKey));
attempt("sign empty", () => crypto.sign("", data, pair.privateKey));
attempt("verify null", () => crypto.verify(null, data, pair.publicKey, signature));
attempt("verify sha256", () => crypto.verify("sha256", data, pair.publicKey, signature));
attempt("verify unknown", () => crypto.verify("nope", data, pair.publicKey, signature));
attempt("sign unknown callback", () => crypto.sign("nope", data, pair.privateKey, () => console.log("unreachable")));

crypto.sign("sha256", data, pair.privateKey, (error: any, value: any) => {
  console.log("sign callback", error?.name, error?.code, value);
  crypto.verify("sha256", data, pair.publicKey, signature, (error2: any, ok: any) => {
    console.log("verify callback", error2?.name, error2?.code, ok);
    crypto.sign(null, data, pair.privateKey, (error3: any, value3: any) => {
      console.log("sign callback null", error3, value3.length);
    });
  });
});
