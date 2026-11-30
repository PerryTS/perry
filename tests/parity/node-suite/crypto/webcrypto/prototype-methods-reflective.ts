const proto = SubtleCrypto.prototype;
const data = new TextEncoder().encode("perry");
const hex = (b: ArrayBuffer) => Array.from(new Uint8Array(b), (x) => x.toString(16).padStart(2, "0")).join("");

console.log(crypto.subtle instanceof SubtleCrypto, Object.getPrototypeOf(crypto.subtle) === proto);
for (const name of ["encrypt", "digest", "getPublicKey", "unwrapKey", "decapsulateKey"]) {
  const desc = Object.getOwnPropertyDescriptor(proto, name)!;
  console.log(name, typeof desc.value, desc.value.length, desc.writable, desc.enumerable, desc.configurable);
}

console.log("digest", hex(await proto.digest.call(crypto.subtle, "SHA-256", data)));
const key = await proto.generateKey.call(crypto.subtle, { name: "HMAC", hash: "SHA-256" }, true, ["sign", "verify"]) as CryptoKey;
const sig = await proto.sign.call(crypto.subtle, "HMAC", key, data);
console.log("verify", await proto.verify.call(crypto.subtle, "HMAC", key, sig, data));
console.log("export", (await proto.exportKey.call(crypto.subtle, "jwk", key) as JsonWebKey).kty);

try {
  await proto.digest.call({}, "SHA-256", data);
} catch (e: any) {
  console.log("wrong this", e.name, e.code, e.message);
}
