// The salt of a PSS signature: as long as fits by default, and as `saltLength`
// says otherwise. Without one, or with an automatic one, any length verifies.
import crypto from "node:crypto";

const padding = crypto.constants.RSA_PKCS1_PSS_PADDING;
const data = Buffer.from("signed text");
const asked = [undefined, 0, -1, -2, -3, -4, -5, 20, 62, 100, 5000, 2147483647];
const attempt = (run: () => unknown) => {
  try {
    return run();
  } catch (error: any) {
    return `${error.name} ${error.code} ${error.message}`;
  }
};

for (const modulusLength of [512, 1024, 2048]) {
  const { privateKey, publicKey } = crypto.generateKeyPairSync("rsa", { modulusLength });
  const options = (key: crypto.KeyObject, saltLength?: number) =>
    saltLength === undefined ? { key, padding } : { key, padding, saltLength };
  for (const digest of ["sha256", "sha3-512", "md5"]) {
    const lengthOf = (signature: Buffer) => {
      for (let length = 0; length < modulusLength / 8; length++) {
        if (crypto.verify(digest, data, options(publicKey, length), signature)) return length;
      }
    };
    for (const saltLength of asked) {
      const signed = attempt(() => lengthOf(crypto.sign(digest, data, options(privateKey, saltLength))));
      const verified = [0, 20, 32].map((real) =>
        attempt(() => {
          const signature = crypto.sign(digest, data, options(privateKey, real));
          const stream = crypto.createVerify(digest).update(data);
          return [
            crypto.verify(digest, data, options(publicKey, saltLength), signature),
            stream.verify(options(publicKey, saltLength), signature),
            crypto.verify(digest, Buffer.from("other"), options(publicKey, saltLength), signature),
          ].join(" ");
        }));
      console.log(modulusLength, digest, saltLength, "|", signed, "|", verified.join(" | "));
    }
  }
}
