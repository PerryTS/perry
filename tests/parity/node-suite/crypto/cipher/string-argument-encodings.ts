import * as crypto from "node:crypto";

const key = "0123456789abcdef";
const iv = "123456789012";
function show(label: string, run: () => any) {
  try {
    const value = run();
    console.log(label, Buffer.isBuffer(value) ? value.toString("hex") : value);
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
}
const gcm = (): any => crypto.createCipheriv("aes-128-gcm", key, iv);
const tagFor = (aad: any, options?: any): Buffer => {
  const cipher = gcm();
  cipher.setAAD(aad, options);
  cipher.final();
  return cipher.getAuthTag();
};
const known = (label: string, actual: string, expected: string) =>
  console.log("known", label, actual === expected);

known("aad utf8", tagFor("\u00e9a0").toString("hex"), "8baa11ecada55402e59c66a0612a3a94");
known("aad latin1", tagFor("\u00e9a0", { encoding: "latin1" }).toString("hex"), "470ad1547ef77cd84d4aefbfc9cbac41");
known("aad lone surrogate", tagFor("a\ud800b").toString("hex"), "f267ad71f46418a26ef5c38389ba50a6");

// `options.encoding` is the encoding of a string key; a string IV is UTF-8.
for (const [text, encoding] of [
  ["\u00e9".repeat(16), "latin1"],
  ["00112233445566778899aabbccddeeff", "hex"],
  ["00112233445566778899aabbccddeeff", undefined],
  [Buffer.from(key).toString("base64"), "base64"],
  [key, undefined],
  [key, null],
  [key, "nope"],
  [key, 5],
  [Buffer.from(key), "hex"],
  [Buffer.from(key), "nope"],
  [new Uint8Array(Buffer.from(key)), "latin1"],
] as [any, any][]) {
  show(`key ${encoding}:`, () => {
    const cipher = (crypto as any).createCipheriv("aes-128-cbc", text, key, { encoding });
    const sealed = Buffer.concat([cipher.update("text"), cipher.final()]);
    const decipher = (crypto as any).createDecipheriv("aes-128-cbc", text, key, { encoding });
    return `${sealed.toString("hex")} ${decipher.update(sealed, undefined, "utf8")}${decipher.final("utf8")}`;
  });
}
show("lone surrogate iv:", () =>
  crypto.createCipheriv("aes-128-cbc", key, "\ud800" + "a".repeat(13)).final("hex"));
show("order:", () => (crypto as any).createCipheriv(5, 5, key, { encoding: 5 }));
show("order:", () => (crypto as any).createCipheriv("aes-128-cbc", 5, key, { encoding: 5 }));
show("order:", () => (crypto as any).createCipheriv("nope", key, 5, { encoding: "nope" }));

for (const encoding of [undefined, null, "", "utf8", "latin1", "utf16le", "hex", "base64", "nope", 5] as any[]) {
  show(`aad ${encoding}:`, () => tagFor("\u00e9a0", { encoding }));
}
const view = new Uint8Array([0xa0, 0xff]);
for (const aad of [Buffer.from(view), view, new DataView(view.buffer), view.buffer]) {
  console.log("aad bytes:", ["hex", "nope"].map((encoding) => tagFor(aad, { encoding }).equals(tagFor(view))));
}
show("aad after update:", () => {
  const cipher = gcm();
  cipher.update("a");
  return cipher.setAAD("a", { encoding: "nope" });
});

const sealer = gcm();
const sealed = Buffer.concat([sealer.update("hi"), sealer.final()]);
const tag: Buffer = sealer.getAuthTag();
const open = (authTag: any, encoding?: any) => {
  const decipher: any = crypto.createDecipheriv("aes-128-gcm", key, iv);
  console.log("returns this:", decipher.setAuthTag(authTag, encoding) === decipher);
  return decipher.update(sealed, undefined, "utf8") + decipher.final("utf8");
};
for (const encoding of ["latin1", "hex", "base64", "base64url", "utf16le"] as any[]) {
  show(`tag ${encoding}:`, () => open(tag.toString(encoding), encoding));
}
show("tag bytes:", () => open(tag, "nope"));
show("tag view:", () => open(new Uint8Array(tag), "hex"));
show("tag unknown encoding:", () => open(tag.toString("hex"), "nope"));
// A tag has the length the decipher was created with.
show("tag without encoding:", () => open(tag.toString("hex")));
show("tag odd hex:", () => open(tag.toString("hex").slice(0, 31), "hex"));
for (const length of [0, 1, 4, 12, 15]) {
  show("short tag text:", () => open(tag.subarray(0, length).toString("hex"), "hex"));
  show("short tag bytes:", () => open(tag.subarray(0, length)));
}
show("wrong tag:", () => open("00".repeat(16), "hex"));

// Neither method reads a value that is no string and no bytes.
const decipherer = (): any => crypto.createDecipheriv("aes-128-gcm", key, iv);
for (const value of [{}, function named() {}, new String("a0"), [1], 5, true, 12n, Symbol("s"), null, undefined] as any[]) {
  show("aad type:", () => gcm().setAAD(value));
  show("aad type:", () => gcm().setAAD(value, { encoding: "hex" }));
  show("tag type:", () => decipherer().setAuthTag(value));
  show("tag type:", () => decipherer().setAuthTag(value, "nope"));
}
show("no aad:", () => gcm().setAAD());
show("no tag:", () => decipherer().setAuthTag());
show("tag type before state:", () => {
  const decipher = decipherer();
  decipher.setAuthTag(tag);
  decipher.setAuthTag({});
});
show("tag state before length:", () => {
  const decipher = decipherer();
  decipher.setAuthTag(tag);
  decipher.setAuthTag("00", "hex");
});

const lengths: any[] = [undefined, null, 0, 1, 3, 4, 5, 8, 11, 12, 13, 16, 17, 2 ** 31, -1, 1.5, NaN, "12", true, {}];
for (const algorithm of ["aes-128-gcm", "chacha20-poly1305", "aes-128-cbc"]) {
  const text = algorithm === "chacha20-poly1305" ? key + key : key;
  const nonce = algorithm === "aes-128-cbc" ? key : iv;
  for (const authTagLength of lengths) {
    show(`${algorithm} authTagLength:`, () => {
      (crypto as any).createCipheriv(algorithm, text, nonce, { authTagLength });
      return "accepted";
    });
  }
}
show("order:", () => (crypto as any).createCipheriv("aes-128-gcm", "a", iv, { authTagLength: 5 }));
show("order:", () => (crypto as any).createCipheriv("aes-128-gcm", key, "", { authTagLength: 5 }));
show("order:", () => (crypto as any).createCipheriv("nope", key, iv, { authTagLength: -1 }));
show("order:", () => (crypto as any).createCipheriv("aes-128-gcm", key, 5, { authTagLength: -1 }));
for (const plaintextLength of [undefined, null, 0, 3, -1, 1.5, NaN, "3", {}] as any[]) {
  show("plaintextLength:", () => (gcm().setAAD("a", { plaintextLength }), "accepted"));
}
show("order:", () => gcm().setAAD({}, { plaintextLength: -1, encoding: "nope" }));
show("order:", () => gcm().setAAD({}, { plaintextLength: -1, encoding: 5 }));

const reads: string[] = [];
const option = (name: string, value?: any) => (reads.push(name), value);
const aad: any = gcm();
aad.setAAD("a0", {
  get encoding() { return option("encoding", ["he", "x"].join("")); },
  get plaintextLength() { return option("plaintextLength"); },
});
aad.final();
console.log("aad reads:", reads.splice(0).join(), aad.getAuthTag().equals(tagFor("a0", { encoding: "hex" })));
(crypto as any).createCipheriv("aes-128-gcm", key, iv, {
  get encoding() { return option("encoding"); },
  get authTagLength() { return option("authTagLength", 12); },
});
console.log("cipher reads:", reads.join());
