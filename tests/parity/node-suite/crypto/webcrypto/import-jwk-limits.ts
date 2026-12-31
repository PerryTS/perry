// A JWK says what it may be used for (`use`, `key_ops`, `ext`, `alg`), and a
// private one also holds its public key. importKey and unwrapKey refuse a JWK
// that does not fit the import, in Node's order and with its errors.

// Ed448, X448, ML-KEM and ML-DSA warn on Node.
(process as any).emitWarning = () => undefined;

const subtle = crypto.subtle as any;

async function show(label: string, run: () => Promise<any>) {
  try {
    const key = await run();
    console.log(label, key.type, key.extractable, key.usages.join());
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
}

const rsa = { hash: "SHA-256", modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]) };
// name, algorithm, usages of the pair, usage of the import, another usage,
// `use`, `alg` that fits, `alg` that does not
const kinds: [string, any, string[], string, string, string, string, string][] = [
  ["HMAC", { name: "HMAC", hash: "SHA-256" }, ["sign"], "sign", "verify", "sig", "HS256", "HS512"],
  ["AES-GCM", { name: "AES-GCM", length: 128 }, ["encrypt"], "encrypt", "decrypt", "enc", "A128GCM", "A256GCM"],
  ["AES-CBC", { name: "AES-CBC", length: 192 }, ["encrypt"], "encrypt", "decrypt", "enc", "A192CBC", "A192GCM"],
  ["AES-CTR", { name: "AES-CTR", length: 256 }, ["encrypt"], "encrypt", "decrypt", "enc", "A256CTR", "A128CTR"],
  ["AES-KW", { name: "AES-KW", length: 128 }, ["wrapKey"], "wrapKey", "unwrapKey", "enc", "A128KW", "A256KW"],
  ["RSASSA", { ...rsa, name: "RSASSA-PKCS1-v1_5" }, ["sign", "verify"], "sign", "verify", "sig", "RS256", "RS512"],
  ["RSA-PSS", { ...rsa, name: "RSA-PSS" }, ["sign", "verify"], "sign", "verify", "sig", "PS256", "RS256"],
  ["RSA-OAEP", { ...rsa, name: "RSA-OAEP" }, ["encrypt", "decrypt"], "decrypt", "encrypt", "enc", "RSA-OAEP-256", "RSA-OAEP"],
  ["P-256", { name: "ECDSA", namedCurve: "P-256" }, ["sign", "verify"], "sign", "verify", "sig", "ES256", "ES512"],
  ["P-384", { name: "ECDSA", namedCurve: "P-384" }, ["sign", "verify"], "sign", "verify", "sig", "ES384", "ES256"],
  ["P-521", { name: "ECDSA", namedCurve: "P-521" }, ["sign", "verify"], "sign", "verify", "sig", "ES512", "ES256"],
  ["ECDH", { name: "ECDH", namedCurve: "P-256" }, ["deriveBits"], "deriveBits", "sign", "enc", "ECDH-ES", "any"],
  ["Ed25519", { name: "Ed25519" }, ["sign", "verify"], "sign", "verify", "sig", "EdDSA", "ES256"],
  ["Ed448", { name: "Ed448" }, ["sign", "verify"], "sign", "verify", "sig", "Ed448", "Ed25519"],
  ["X25519", { name: "X25519" }, ["deriveBits"], "deriveBits", "sign", "enc", "ECDH-ES", "any"],
  ["X448", { name: "X448" }, ["deriveBits"], "deriveBits", "sign", "enc", "ECDH-ES", "any"],
  ["ML-DSA-44", { name: "ML-DSA-44" }, ["sign", "verify"], "sign", "verify", "sig", "ML-DSA-44", "ML-DSA-65"],
  ["ML-KEM-768", { name: "ML-KEM-768" }, ["encapsulateBits", "decapsulateBits"], "decapsulateBits", "encapsulateBits", "enc", "ML-KEM-768", "ML-KEM-512"],
];
for (const [name, algorithm, usages, usage, otherUsage, use, alg, otherAlg] of kinds) {
  const material = async () => {
    const made = await subtle.generateKey(algorithm, true, usages);
    const { key_ops, ext, alg, ...jwk } = await subtle.exportKey("jwk", made.privateKey ?? made);
    return name.startsWith("ML-") ? { ...jwk, alg: name } : jwk;
  };
  const jwk: any = await material();
  const other: any = await material();
  const otherUse = use === "sig" ? "enc" : "sig";
  const without = (member: string) => {
    const { [member]: _, ...rest } = jwk;
    return rest;
  };
  const load = (label: string, members: any, extractable = true, from = jwk) =>
    show(`${name} ${label}`, () =>
      subtle.importKey("jwk", { ...from, ...members }, algorithm, extractable, [usage]));

  await load("all fit", { use, alg, ext: true, key_ops: [otherUsage, "unknown", usage] });
  await load("ext false", { ext: false });
  await load("ext 0", { ext: 0 });
  await load("ext false, not extractable", { ext: false }, false);
  await load("use", { use: otherUse });
  await load("no key_ops", { key_ops: [] });
  await load("key_ops", { key_ops: [otherUsage] });
  await load("key_ops twice", { key_ops: [usage, usage] });
  await load("key_ops a string", { key_ops: usage });
  await load("alg", { alg: otherAlg });
  await load("use, key_ops, ext", { use: otherUse, key_ops: [otherUsage], ext: false });
  await load("key_ops, ext", { key_ops: [otherUsage], ext: false });
  await load("ext, alg", { ext: false, alg: otherAlg });
  await load("kty, ext", { kty: "none", ext: false });
  await load("no kty", {}, true, without("kty"));
  if (jwk.crv) await load("crv, alg", { crv: "none", alg: otherAlg });
  for (const member of ["k", "x", "y", "dp", "dq", "qi", "pub"]) {
    if (jwk[member] !== undefined) await load(`no ${member}`, {}, true, without(member));
  }
  // The public key of another private key.
  if (jwk.crv) {
    await load("other x", { x: other.x });
    await load("other d", { d: other.d });
    const pad = (value: string) => value.padEnd(Math.ceil(value.length / 4) * 4, "=");
    await load("padded", { x: pad(jwk.x), d: pad(jwk.d) });
  }
  if (jwk.y) {
    await load("other y", { y: other.y });
    await load("other x and y", { x: other.x, y: other.y });
  }
}

// Members as other programs write them.
const ecdsa = { name: "ECDSA", namedCurve: "P-256" };
const bytes = (text: string) => Buffer.from(text, "base64url");
// `x` and `d` begin with a zero byte.
const zeros: any = {
  kty: "EC",
  crv: "P-256",
  x: "AIRdMhPgM63w9_oIX6hFBo_pRMvjZI50sgi2I-PWpVM",
  y: "6lKZWGYJPPVflsnv1ZfRTcDrTph5azDMCE5J06YpkFs",
  d: "AH4QcYFexCewFHVuSzA7nhSPGUjB6VLHqiOQ3j4jzsI",
};
const shorter = (text: string) => bytes(text).subarray(1).toString("base64url");
const longer = (text: string) => Buffer.concat([Buffer.alloc(1), bytes(text)]).toString("base64url");
const standard = (text: string) => bytes(text).toString("base64");
const change = (jwk: any, members: string[], how: (text: string) => string) => {
  const changed = { ...jwk };
  for (const member of members) changed[member] = how(changed[member]);
  return changed;
};
const { d: _d, ...zerosPublic } = zeros;
const signer = (label: string, jwk: any) =>
  show(label, () => subtle.importKey("jwk", jwk, ecdsa, true, ["sign"]));
const verifier = (label: string, jwk: any, algorithm: any = ecdsa) =>
  show(label, () => subtle.importKey("jwk", jwk, algorithm, true, ["verify"]));
await signer("EC without leading zeros", change(zeros, ["x", "d"], shorter));
await signer("EC with more zeros", change(zeros, ["x", "y"], longer));
await signer("EC in standard base64", change(zeros, ["x", "y", "d"], standard));
await verifier("EC public without leading zeros", change(zerosPublic, ["x"], shorter));
await verifier("EC public in standard base64", change(zerosPublic, ["x", "y"], standard));
await verifier("EC lower-case alg", { ...zerosPublic, alg: "es256" });
await signer("EC d null", { ...zerosPublic, d: null });
await show("EC d null, usages of a public key", () =>
  subtle.importKey("jwk", { ...zerosPublic, d: null }, ecdsa, true, ["verify"]));
await show("EC no usages, ext", () => subtle.importKey("jwk", { ...zeros, ext: false }, ecdsa, true, []));
await show("EC no usages", () => subtle.importKey("jwk", zeros, ecdsa, true, []));

const pkcs1 = { ...rsa, name: "RSASSA-PKCS1-v1_5" };
const pss = { ...rsa, name: "RSA-PSS" };
const oaep = { ...rsa, name: "RSA-OAEP", hash: "SHA-1" };
const pair = await subtle.generateKey(pkcs1, true, ["sign", "verify"]);
const { key_ops, ext, alg, ...rsaPrivate } = await subtle.exportKey("jwk", pair.privateKey);
const rsaPublic = { kty: "RSA", n: rsaPrivate.n, e: rsaPrivate.e };
await verifier("RSA from a key set", { ...rsaPublic, kid: "1", use: "sig", alg: "RS256", x5t: "q" }, pkcs1);
await verifier("RSA RS256 as PSS", { ...rsaPublic, alg: "RS256" }, pss);
await show("RSA RSA1_5 as OAEP", () => subtle.importKey("jwk", { ...rsaPublic, alg: "RSA1_5" }, oaep, true, ["encrypt"]));
await verifier("RSA in standard base64", change(rsaPublic, ["n"], standard), pkcs1);
for (const member of ["alg", "use", "key_ops", "ext"]) {
  await verifier(`RSA ${member} null`, { ...rsaPublic, [member]: null }, pkcs1);
}
await show("RSA in standard base64, private", () =>
  subtle.importKey("jwk", change(rsaPrivate, ["n", "d", "p", "q"], standard), pkcs1, true, ["sign"]));
await show("RSA private of n, e and d", () =>
  subtle.importKey("jwk", { ...rsaPublic, d: rsaPrivate.d }, pkcs1, true, ["sign"]));

const hmac = { name: "HMAC", hash: "SHA-256" };
const text = { kty: "oct", k: "AAAAAAAAAAAAAAAAAAAAAA" };
for (const [label, jwk] of [
  ["padded k", { ...text, k: `${text.k}==` }],
  ["empty k", { ...text, k: "" }],
  ["alg a number", { ...text, alg: 5 }],
  ["k a number", { ...text, k: 1234 }],
  ["k a symbol", { ...text, k: Symbol("AAAA") }],
  ["key_ops a Set", { ...text, key_ops: new Set(["sign"]) }],
  ["key_ops of a symbol", { ...text, key_ops: [Symbol("sign")] }],
  ["inherited members", Object.create(text)],
] as [string, any][]) {
  await show(`HMAC ${label}`, () => subtle.importKey("jwk", jwk, hmac, true, ["sign"]));
}

// Each member is read once, so a getter cannot change the key after the check.
let reads = 0;
const changing = {
  kty: "oct",
  get k() {
    reads += 1;
    return reads === 1 ? "AQEBAQEBAQEBAQEBAQEBAQ" : "AgICAgICAgICAgICAgICAg";
  },
};
const once = await subtle.importKey("jwk", changing, "AES-GCM", true, ["encrypt"]);
console.log("k of a getter", reads, Buffer.from(await subtle.exportKey("raw", once)).toString("hex"));
// The members are read by name, and before the other arguments: what a getter
// changes later does not lift a limit that has been read.
const order: string[] = [];
const watched = new Proxy({ ...text }, {
  get: (target: any, key) => (order.push(String(key)), target[key]),
});
await subtle.importKey("jwk", watched, hmac, true, ["sign"]);
console.log(order.join(" "));
const closed = { ...text, k: "AAAAAAAAAAAAAAAAAAAAAA", ext: false };
await show("key_ops that opens ext", () => {
  const jwk = {
    ...closed,
    get key_ops() {
      this.ext = true;
      return ["encrypt"];
    },
  };
  return subtle.importKey("jwk", jwk, "AES-GCM", true, ["encrypt"]);
});
await show("an algorithm that opens ext", () => {
  const jwk = { ...closed };
  const algorithm = {
    get name() {
      jwk.ext = true;
      return "AES-GCM";
    },
  };
  return subtle.importKey("jwk", jwk, algorithm, true, ["encrypt"]);
});
await show("an algorithm that throws", () => {
  const algorithm = {
    name: "HMAC",
    get hash() {
      throw new RangeError("hash");
    },
  };
  return subtle.importKey("jwk", closed, algorithm, false, ["sign"]);
});
for (const [name, member, usages] of [
  ["Ed25519", "d", ["sign", "verify"]],
  ["ECDSA", "d", ["sign", "verify"]],
  ["RSA-PSS", "d", ["sign", "verify"]],
  ["ML-DSA-44", "priv", ["sign", "verify"]],
] as [string, string, string[]][]) {
  const algorithm = { ...rsa, name, namedCurve: "P-256" };
  const pair = await subtle.generateKey(algorithm, true, usages);
  const jwk = await subtle.exportKey("jwk", pair.privateKey);
  if (member === "priv") jwk.alg = name;
  delete jwk.key_ops;
  for (const [label, later] of [["is gone", undefined], ["is another", "AQAB"]]) {
    let reads = 0;
    const from = Object.defineProperty({ ...jwk }, member, {
      get: () => (++reads === 1 ? jwk[member] : later),
    });
    await show(`${name} ${member} that ${label} later`, () =>
      subtle.importKey("jwk", from, algorithm, true, ["sign"]));
    console.log("reads", reads);
  }
  await show(`${name} ${member} a symbol`, () =>
    subtle.importKey("jwk", { ...jwk, [member]: Symbol("AQAB") }, algorithm, true, ["sign"]));
  await show(`${name} ${member} that throws`, () => {
    const from = Object.defineProperty({ ...jwk }, member, {
      get: () => {
        throw new RangeError(member);
      },
    });
    return subtle.importKey("jwk", from, algorithm, true, ["sign"]);
  });
}
await show("a getter that throws", () => {
  const jwk = {
    ...text,
    get ext() {
      throw new RangeError("ext");
    },
  };
  return subtle.importKey("jwk", jwk, hmac, true, ["sign"]);
});

// Empty usages are refused last.
for (const [label, jwk, algorithm] of [
  ["HMAC", text, hmac],
  ["AES-GCM", text, "AES-GCM"],
  ["RSA", rsaPrivate, pkcs1],
] as [string, any, any][]) {
  const load = (extra: any) => () => subtle.importKey("jwk", { ...jwk, ...extra }, algorithm, true, []);
  await show(`${label} no usages`, load({}));
  await show(`${label} no usages, ext`, load({ ext: false }));
}
await show("RSA public, no usages", () => subtle.importKey("jwk", rsaPublic, pkcs1, true, []));

const iv = new Uint8Array(12);
const wrapping = await subtle.importKey("raw", new Uint8Array(16), "AES-GCM", false, ["encrypt", "unwrapKey"]);
const secret = { kty: "oct", k: "AAAAAAAAAAAAAAAAAAAAAA" };
const wrapped: [string, any][] = [
  ["all fit", { ...secret, use: "enc", alg: "A128GCM", ext: true, key_ops: ["decrypt", "encrypt"] }],
  ["ext", { ...secret, ext: false }],
  ["use", { ...secret, use: "sig" }],
  ["key_ops", { ...secret, key_ops: ["decrypt"] }],
  ["key_ops twice", { ...secret, key_ops: ["encrypt", "encrypt"] }],
  ["alg", { ...secret, alg: "A256GCM" }],
  ["kty", { ...secret, kty: "RSA" }],
  ["no kty", { k: secret.k }],
  ["no k", { kty: "oct" }],
  ["short k", { kty: "oct", k: "AAAA" }],
  ["an array", []],
];
for (const number of ["123", "123.0", "1e21"]) {
  const data = new TextEncoder().encode(`{"kty":"oct","k":${number}}`);
  const sealed = await subtle.encrypt({ name: "AES-GCM", iv }, wrapping, data);
  const key = await subtle.unwrapKey("jwk", sealed, wrapping, { name: "AES-GCM", iv }, hmac, true, ["sign"]);
  console.log(`unwrapKey k ${number}`, Buffer.from(await subtle.exportKey("raw", key)).toString("hex"));
}
const json = JSON.stringify(secret);
const texts: [string, string, any?, string[]?][] = [
  ["no JSON, another usage", "{", "AES-GCM", ["sign"]],
  ["no usages, ext", '{"kty":"oct","k":"AAAA","ext":false}', "AES-GCM", []],
  ["no usages", json, "AES-GCM", []],
  ["padded k", JSON.stringify({ ...secret, k: `${secret.k}==` })],
  ["k in standard base64", JSON.stringify({ ...secret, k: "/".repeat(22) })],
  ["byte order mark", `\ufeff${json}`],
  ["zero byte at the end", `${json}\0`],
  ["null", "null"],
  ["key_ops null", JSON.stringify({ ...secret, key_ops: null })],
  ["kty null", JSON.stringify({ ...secret, kty: null })],
  ["alg null", JSON.stringify({ ...secret, alg: null })],
  ["ext -0", json.replace("}", ',"ext":-0}')],
  ["k a number", '{"kty":"oct","k":1234}', hmac, ["sign"]],
  ["k a list", '{"kty":"oct","k":["AAAA"]}', hmac, ["sign"]],
  ["empty k", '{"kty":"oct","k":""}', hmac, ["sign"]],
];
for (const [label, value] of wrapped) texts.push([label, JSON.stringify(value)]);
for (const [label, value, algorithm = "AES-GCM", usages = ["encrypt"]] of texts) {
  const data = new TextEncoder().encode(value);
  const sealed = await subtle.encrypt({ name: "AES-GCM", iv }, wrapping, data);
  await show(`unwrapKey ${label}`, () =>
    subtle.unwrapKey("jwk", sealed, wrapping, { name: "AES-GCM", iv }, algorithm, true, usages));
}
