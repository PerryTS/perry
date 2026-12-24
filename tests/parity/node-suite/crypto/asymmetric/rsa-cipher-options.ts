// The padding, digests, label and encoding that the options of publicEncrypt,
// privateDecrypt, privateEncrypt and publicDecrypt name.
import * as crypto from "node:crypto";

const privateKey = `-----BEGIN PRIVATE KEY-----
MIICdwIBADANBgkqhkiG9w0BAQEFAASCAmEwggJdAgEAAoGBAMZcrbmho19svslY
Fc2otPWG6muWp+VggHDgEDYseCuOYJpQt9DyCSZe5KTY00N937VAodKZeOgBKLCc
CmLuHPQlkCnRK6LUMPPxBrph75d1DMSgKmBYPJKCbmAsVLCNViXeLPqNUVAnArro
U+pt3Qmg13EfZ7YqD2SvkdmZjMXtAgMBAAECgYEAgjNJEKSJQNR3Ml+wCArppJOH
AVGlKMk75VsdKQHtauGMhR3gWbTUzqvQtmdf3Fgd47Hlxf9YvigsligGJUOYGnys
l90ajqe22bM+8/Acybx6w7Ao8SQMfbfPCmB/ski1kgsYaYa0Dkr8f+Q+Zgmf6up5
jjWZ4GRFeuaAjmPzdZ0CQQDwhO8oAP/XLJg65bzVY7MJhIQPLBTvvE3NYd6QTl70
mI0Da3Y9+gK3ZsoUrYlehroqbX8hxBxbl1jaow4IMIy7AkEA0yEdPX16WK9wZBzF
HS86YGyn4m5OF5wFGYX3xaJ0Otaoppv/Rw23eqA8+RrJohSc0zH4hKt5ZVApIqDL
VrHhdwJAauvNnU0EbtVmPxiOH5aYqqx8QHpqPEDLnXfahvAwCjAez9xfziFsP7e0
MgkLPjhKXj4a/BnAOX9IgrllrYJXrQJBALn8PcnhM1nUkmlefrXK2N4AWZQ6H0jl
BAkL3syW41TBrCe43BQ3nR3E8nFui5jgF5ZkOsyEUZhSGSqMAxQH9tkCQEorgRlk
0UvRfkTib8vkuUiKUW/FJ/Zh6mPDaWXDbEPRY22kaDHpr+gL3vX7KaRWHZ5StfCy
7AsWwB352bQz2PI=
-----END PRIVATE KEY-----`;
const publicKey = crypto.createPublicKey(privateKey);

const fromNode: [string, any, string][] = [
  ["PKCS1", {"padding":1}, "SDW1E31GT9+yybmKsLLkh0ACyCSVbn+Dw/vyS4oqgKNHguGazVTnMPVx5N9Y6TeSiw92mUNt/TikOmQSHexscyLywPOo/JC0Fd1ZfFmPXGVF1IeD7NT7+VAO4XBvGvsGr/xIjSqLS5l/R+wtgSNPF7R682Vlq7ivEOZMbMB6qU8="],
  ["OAEP, SHA-1", {}, "F9nQXypO9RxhOdhKSbjj9dDcmmutEvWEoFfQ+eupN31lgpWYJot+FXfEmBjaESHCZJit69gA9WDJloq+BIVASQ+n14aaEvoPhCi56fiCbFxOGMSdel3MpXVyFeBHprAlKQm8IaRZhIktYiRE1jQISmtP0eU0xSohMFSRJNB0O4U="],
  ["OAEP, SHA-256, label", {"oaepHash":"sha256","oaepLabel":"label"}, "DLXLVpTgGhDMmWkSeZZ79LxLHDe7ZQc1JbJBhZD6xUaOhRC6A4D0m6UI9kcVyh8cCChUiOpWqiCEh2igDr4G+FgKLG7/du3EHqQtMkx0tFTojWBdhWFHvWfaGrmVFaskonhnm2YYre5e0UROn1siT0xES86z4c3cunJ2pudfCyk="],
  ["OAEP, SHA-256, mask of SHA-1", {"oaepHash":"sha256","mgf1Hash":"sha1"}, "fBtIJSKpJOmucaZzja6esXFVaNlItwQmTfBhDWBfLnifTghpZyJkeKd6f/33F5NUeCvArat4ZWydI3FJ9dT6fnhqHc9/Pqhq7NMmxDtG6KkaoH30gSkdwyvmOGFyBlWzQ9ASxZrQDRh+JOnKH9YJOLZfKQt7pFVlGPjpFVX0kRo="],
  ["OAEP, SHA-1, mask of sha256", {"mgf1Hash":"sha256"}, "sHjnjuMTArW7b/G6cjvgeEwBMgNmbz6VBrkAVGQuXW0+BvGPfOiUZ8cFpEuR2xtlvdHvvJ0IINDqIY6Pt29RM2zqdtdXLvWaAvErp3elF3aVxOrXbU8G6jW6D0INbNUxTLy3GcnP9Js3PTP0lqoKFBiTuVDjYgG8Es0nDwysKC8="],
  ["OAEP, sha256, mask of sha512, label", {"oaepHash":"sha256","mgf1Hash":"sha512","oaepLabel":"label"}, "hfK6DH/Co++NPxJ5IAWXG61QtDHxSHbT1dk6oUCILBu1eOVYu3Lc39oRovYjma/PLFZPxF5oEz5SVWPckPRThDN5JFntsj1pKkRhOYXcq4h6Bbff6uHU346kVAHZfMf2JbRdfp5pB7Py1sAwk9u4MlMzNmC4hzQGfPCndg4xTQ8="],
  ["OAEP, md5, mask of sha384", {"oaepHash":"md5","mgf1Hash":"sha384"}, "PJxqNfhGcL68AYM91XPOO6RuGzJnBvGKb8/ddbL0Z+N/valQa2v1NsexdK85yjFxsq2uUaiKrGbQQ3DhI6ta/e/g5zKD8rmQwvKVo0X1kASJVmobN3Nwau+jKa6NwCTskjT1LaRzDS7ViKTuSrVn/k/jRiaBEMMPELRcBW5fQcQ="],
  ["OAEP, SHA2-256, mask of ripemd160", {"oaepHash":"SHA2-256","mgf1Hash":"ripemd160"}, "UTeZ32DjBCxflcUzKN+kTSEiaB4M8DfFF2/7mb86laHCK6vthWK6q1b8WCmuKj/jbC6THGEAV+DOwpq68Op6SSW+/Dlx6BCSYQZZjc9F2xHsJq1u60qFwxiXGi+U6i1CCCpt70dT9kCibIYhOQpOwbs7wk4+UpEINDF1dNxVTTs="],
];

const { RSA_PKCS1_PADDING, RSA_NO_PADDING, RSA_PKCS1_OAEP_PADDING } = crypto.constants;
const message = Buffer.from("hello");
const block = Buffer.concat([Buffer.alloc(123), message]);
type Bytes = Buffer | string;
const encrypt = (options: any, data: any = message) =>
  crypto.publicEncrypt({ key: publicKey, ...options }, data);
const decrypt = (options: any, data: Bytes) =>
  crypto.privateDecrypt({ key: privateKey, ...options }, data as any);
const sign = (options: any, data: any = message) =>
  crypto.privateEncrypt({ key: privateKey, ...options }, data);
const recover = (options: any, data: Bytes) =>
  crypto.publicDecrypt({ key: publicKey, ...options }, data as any);
const show = (name: string, run: () => any) => {
  try {
    const value = run();
    console.log(name, Buffer.isBuffer(value) ? value.toString() : value);
  } catch (error: any) {
    console.log(name, "threw", error.name, error.code, error.message);
  }
};

for (const [name, options, data] of fromNode) {
  show(name, () => decrypt(options, Buffer.from(data, "base64")));
}

for (const oaepHash of [
  "sha1", "sha224", "sha256", "SHA256", "RSA-SHA256", "sha384", "sha512-224", "sha512-256", "md5",
  "ripemd160", "sha512256", "nope", "", undefined, null, 1, {},
] as any[]) {
  const label = `oaepHash ${typeof oaepHash} ${String(oaepHash)}`;
  show(label, () => decrypt({ oaepHash }, encrypt({ oaepHash })));
  show(`${label}, other`, () => decrypt({ oaepHash: "sha224" }, encrypt({ oaepHash })));
}
for (const mgf1Hash of ["sha1", "sha256", "sha512256", "nope", undefined, null, 1] as any[]) {
  const options = { oaepHash: "sha256", mgf1Hash };
  show(`mgf1Hash ${String(mgf1Hash)}`, () => decrypt(options, encrypt(options)));
  show(`mgf1Hash ${String(mgf1Hash)}, other`, () => decrypt({ oaepHash: "sha256" }, encrypt(options)));
}
// The digest of the mask is any of them, whatever `oaepHash` is.
const digests = [
  "sha1", "sha224", "sha256", "sha384", "sha512-224", "sha512-256", "md5", "ripemd160", "SHA2-256",
  "sha2-512/256", "ssl3-md5",
];
for (const oaepHash of [undefined, ...digests]) {
  for (const mgf1Hash of digests) {
    const options = { oaepHash, mgf1Hash, oaepLabel: "label" };
    show(`${oaepHash}, mask of ${mgf1Hash}`, () => decrypt(options, encrypt(options)));
  }
}
const mixed = { oaepHash: "sha256", mgf1Hash: "sha384", oaepLabel: "label" };
for (const wrong of [{ mgf1Hash: "sha512" }, { mgf1Hash: undefined }, { oaepHash: "sha1" }, { oaepLabel: "x" }]) {
  show(`mixed pair, wrong ${Object.keys(wrong)}`, () => decrypt({ ...mixed, ...wrong }, encrypt(mixed)));
}
show("mixed pair, swapped", () =>
  decrypt({ ...mixed, oaepHash: "sha384", mgf1Hash: "sha256" }, encrypt(mixed)));

const labels: any[] = [
  "x", "", Buffer.from("x"), new Uint8Array(0), new DataView(new ArrayBuffer(2)), new ArrayBuffer(3),
  undefined, null, 1, {}, [],
];
for (const oaepLabel of labels) {
  const label = `oaepLabel ${typeof oaepLabel} ${oaepLabel?.constructor?.name}`;
  show(label, () => decrypt({ oaepLabel }, encrypt({ oaepLabel })));
  show(`${label}, none`, () => decrypt({}, encrypt({ oaepLabel })));
}
show("label in hex", () => decrypt({ oaepLabel: "ab" }, encrypt({ oaepLabel: "6162", encoding: "hex" })));

const paddings: any[] = [1, 3, 4, 2, 7, -1, 0, null, undefined, NaN, "1", "x", 1.5, 2 ** 32 + 1, true, {}];
for (const padding of paddings) {
  const label = `padding ${typeof padding} ${String(padding)}`;
  const data = padding === RSA_NO_PADDING ? block : message;
  const text = (bytes: Buffer) => bytes.subarray(bytes.length - 5);
  show(`${label}, public`, () => text(decrypt({ padding }, encrypt({ padding }, data))));
  show(`${label}, private`, () => text(recover({ padding }, sign({ padding }, data))));
  if (padding !== 7) show(`${label}, decrypt`, () => Buffer.isBuffer(decrypt({ padding }, encrypt({}))));
}
const pkcs1 = { padding: RSA_PKCS1_PADDING };
const raw = { padding: RSA_NO_PADDING };
show("PKCS1 ignores a label", () => decrypt(pkcs1, encrypt({ ...pkcs1, oaepLabel: "x" })));
show("PKCS1, unknown digest", () => encrypt({ ...pkcs1, oaepHash: "nope" }));
show("OAEP for privateEncrypt", () => sign({ padding: RSA_PKCS1_OAEP_PADDING }));

for (const [name, run] of [["public", encrypt], ["private", sign]] as [string, typeof encrypt][]) {
  for (const size of [0, 5, 127, 128, 129]) {
    show(`unpadded, ${name}, ${size}`, () => run(raw, Buffer.alloc(size)).toString("hex"));
  }
  show(`unpadded, ${name}, too large`, () => run(raw, Buffer.alloc(128, 255)));
  show(`PKCS1, ${name}, 117`, () => run(pkcs1, Buffer.alloc(117)).length);
  show(`PKCS1, ${name}, 118`, () => run(pkcs1, Buffer.alloc(118)));
}
show("OAEP 86", () => encrypt({}, Buffer.alloc(86)).length);
show("OAEP 87", () => encrypt({}, Buffer.alloc(87)));
show("OAEP, SHA-256, 62", () => encrypt({ oaepHash: "sha256" }, Buffer.alloc(62)).length);
show("OAEP, SHA-256, 63", () => encrypt({ oaepHash: "sha256" }, Buffer.alloc(63)));

// PKCS #1 v1.5 has no error for wrong padding: the message comes from the key
// and the data, so it is the same in every program.
for (const [name, options] of [["PKCS1", pkcs1], ["unpadded", raw], ["OAEP", {}]] as [string, any][]) {
  for (const size of [0, 1, 10, 127, 128, 129]) {
    show(`${name}, decrypt ${size}`, () => decrypt(options, Buffer.alloc(size, 1)).toString("hex"));
  }
  show(`${name}, decrypt too large`, () => decrypt(options, Buffer.alloc(128, 255)));
}

// The type-1 blocks that publicDecrypt accepts and refuses.
const type1 = (head: number[], filler: number, tail: number[]) => {
  const start = [...head, ...Array(filler).fill(255), ...tail];
  return sign(raw, Buffer.from([...start, ...Array(128 - start.length).fill(7)]));
};
show("block", () => recover({}, type1([0, 1], 8, [0])).length);
show("block, 7 bytes of padding", () => recover({}, type1([0, 1], 7, [0])));
show("block, no end", () => recover({}, type1([0, 1], 126, [])));
show("block, other byte", () => recover({}, type1([0, 1], 20, [5])));
show("block, type 2", () => recover({}, type1([0, 2], 20, [0])));
show("block, no zero", () => recover({}, type1([1, 1], 20, [0])));
show("block, empty message", () => recover({}, type1([0, 1], 125, [0])).length);
for (const size of [0, 10, 129]) show(`publicDecrypt ${size}`, () => recover({}, Buffer.alloc(size)));

for (const encoding of [
  "utf8", "hex", "HEX", "base64", "base64url", "latin1", "utf16le", "buffer", "nope", "", null, 1, {},
] as any[]) {
  const label = `encoding ${typeof encoding} ${String(encoding)}`;
  show(label, () => decrypt({}, encrypt({ encoding }, "6162")).toString("hex"));
  show(`${label}, private`, () => recover({}, sign({ encoding }, "6162")).toString("hex"));
}
// `encoding` also decodes the text of a key and of its passphrase.
const hex = (text: string) => Buffer.from(text).toString("hex");
// Encrypted once: a wrong passphrase gives another error for some salts.
const locked = `-----BEGIN ENCRYPTED PRIVATE KEY-----
MIIC5TBfBgkqhkiG9w0BBQ0wUjAxBgkqhkiG9w0BBQwwJAQQSrYKHQXIOqMc9fes
ldY7rQICCAAwDAYIKoZIhvcNAgkFADAdBglghkgBZQMEASoEEGG6q9gSD+KNs36n
2Gf8QOMEggKAYomKG5Pnpxvmcm6K1S+WrD7N3zzFJToHdF7AtKK9SPekeNwfskf6
vMFqaR4hoZ4zpSmLdefe2j8ldCEMbO983kp+g7sTINfAtzvl3Kr/MszTG2ag4ZYW
NFrx6unXdJ+f0eWB7VrDmLs/GtJ8Zbe3EC7BvbVkXDjgw1N1Hlzz6VLcu556+m0b
vRjB54maW2NwgrS0b7R9lPVI5+TtgwPKDwyxjsjWpExR3xB1h0Y7tfg+W6P4FIy9
bk50TR08BOYGKQbOUNEgQA6aU0pdFyUPoGzz9medGHDWyQdwcDccriBlkKjd63br
7Lbc22NB/Wp6A8LgXRs8Ue/bP/2osM5N9B8yXwb9HgpXPi9VgGrCAxvVYwt6kY2W
Y0aYO5aj9mXAaOESLfDjGgdV8UmAc8NCabvQUNp/Es8yuNXriMO+wRUaoGz5HQ/E
f2qOvJxeaWdclQnx/ZtNAbmXzOBJjGHkJ/UvnO3AWOwNkR7thyJUFSSgg4TCw/hT
xCtqwuGCaGjMwal/IzKGSQb0HrJxtJWh53gduEOalpi8UbxbGH5HoxXo36Z+MZ63
hPCoMJWh8ZhEP0q3uNo7Oxm7AOzVE7ADbvxAuqe5Nxw+uAadBV4RPOaWL1qmLV3G
TBWWrQ8Wu8oUE7lioelwCyzgQSGUjdXP7c/6nAG8m/TFuE8xgNho6rOdKdXv6Pib
wmMLxLh/FgJNuF5/WmZJHxqp8P5S/HLzw5vpVscsCOMhKj3XEAVMT4cY59iomBca
eN1idmVz89aY3KUvLQDwKKIGZjzxYAweb6gd5oyhMKCUQgNILuXt9oudgMfa+u2U
f/pYuwQhC/rQFMuls876Ou8OpfriAQ3DlQ==
-----END ENCRYPTED PRIVATE KEY-----
`;
for (const encoding of ["utf8", "hex", "base64", "nope", null, 1] as any[]) {
  const keys: [string, any][] = [
    ["text", { key: privateKey }],
    ["hex", { key: hex(privateKey) }],
    ["bytes", { key: Buffer.from(privateKey) }],
    ["bytes, passphrase", { key: Buffer.from(locked), passphrase: "ab" }],
    ["bytes, hex passphrase", { key: Buffer.from(locked), passphrase: "6162" }],
    ["no key", { key: 1 }],
  ];
  for (const [name, options] of keys) {
    const label = `key encoding ${encoding}, ${name}`;
    show(label, () => crypto.createPublicKey({ ...options, encoding }).type);
    show(`${label}, publicEncrypt`, () => crypto.publicEncrypt({ ...options, encoding }, message).length);
  }
  show(`key encoding ${encoding}, KeyObject`, () =>
    crypto.publicEncrypt({ key: publicKey, encoding } as any, message).length);
  show(`key encoding ${encoding}, sign`, () =>
    crypto.sign("sha256", message, { key: hex(privateKey), encoding } as any).length);
}
const der = publicKey.export({ type: "spki", format: "der" });
for (const encoding of ["hex", "base64"] as const) {
  const key = { key: der.toString(encoding), format: "der", type: "spki", encoding } as any;
  show(`key encoding ${encoding}, DER`, () => crypto.createPublicKey(key).type);
}
show("encoding before digest", () => crypto.publicEncrypt({ key: privateKey, encoding: "nope", oaepHash: 1 } as any, message));
const reads: string[] = [];
const seen = new Proxy({ key: publicKey } as any, {
  get: (target, name) => {
    if (["key", "encoding", "padding", "oaepHash", "mgf1Hash", "oaepLabel"].includes(String(name))) {
      reads.push(String(name));
    }
    return target[name];
  },
});
crypto.publicEncrypt(seen, message);
console.log("option reads", reads.join());

show("encoded data", () => decrypt({ encoding: "base64" }, encrypt({}).toString("base64")));
show("encoding of bytes", () => decrypt({}, encrypt({ encoding: "hex" })));

show("digest before data", () => encrypt({ oaepHash: 1, oaepLabel: 1 }, 1));
show("label before data", () => encrypt({ oaepLabel: 1 }, 1));
show("data before digest", () => encrypt({ oaepHash: "nope" }, 1));
