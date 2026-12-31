// `context` of a WebCrypto signature: Ed448 and ML-DSA sign with it, Ed25519
// has no such member and ignores it.
(process as any).emitWarning = () => undefined;

const { subtle } = globalThis.crypto;
const data = new TextEncoder().encode("payload");
const gone = new Uint8Array([97]);
structuredClone(gone.buffer, { transfer: [gone.buffer] });
const contexts: Record<string, any> = {
  none: undefined, empty: new Uint8Array(0), a: new Uint8Array([97]), b: new Uint8Array([98]).buffer,
  "255 bytes": new Uint8Array(255), "256 bytes": new Uint8Array(256),
  detached: gone, "detached buffer": gone.buffer, null: null, string: "a",
};

async function attempt(label: string, run: () => Promise<any>): Promise<any> {
  try {
    const value = await run();
    console.log(label, typeof value === "boolean" ? value : value.byteLength);
    return value;
  } catch (error: any) {
    console.log(label, "threw", error.name, error.message);
  }
}

for (const name of ["Ed25519", "Ed448", "ML-DSA-44"]) {
  const { privateKey, publicKey } = (await subtle.generateKey({ name }, false, ["sign", "verify"])) as any;
  for (const [made, context] of Object.entries(contexts)) {
    const signature = await attempt(`${name} sign ${made}`, () => subtle.sign({ name, context } as any, privateKey, data));
    if (!signature) continue;
    for (const [other, context] of Object.entries(contexts)) {
      await attempt(`${name} made with ${made}, verify ${other}`, () => subtle.verify({ name, context } as any, publicKey, signature, data));
    }
  }
}

// The key is checked before the length of the context.
const long = new Uint8Array(256);
const other = (await subtle.generateKey({ name: "Ed25519" }, false, ["sign", "verify"])) as any;
for (const name of ["Ed448", "ML-DSA-44"]) {
  const { privateKey, publicKey } = (await subtle.generateKey({ name }, false, ["sign", "verify"])) as any;
  const algorithm = { name, context: long } as any;
  await attempt(`${name} sign with the public key`, () => subtle.sign(algorithm, publicKey, data));
  await attempt(`${name} verify with the private key`, () => subtle.verify(algorithm, privateKey, long, data));
  await subtle.sign(algorithm, other.privateKey, data).catch((error: any) => console.log(`${name} sign with another key`, error.name));
  await subtle.verify(algorithm, other.publicKey, long, data).catch((error: any) => console.log(`${name} verify with another key`, error.name));
  await attempt(`${name} long context, short signature`, () => subtle.verify(algorithm, publicKey, new Uint8Array(3), data));
}

// RFC 8032, section 7.4, "1 octet (with context)": the public key and the signature.
const hex = (text: string) => new Uint8Array(text.match(/../g)!.map((byte) => parseInt(byte, 16)));
const key = await subtle.importKey("raw", hex(
  "43ba28f430cdff456ae531545f7ecd0ac834a55d9358c0372bfa0c6c6798c0866aea01eb00742802b8438ea4cb82169c235160627b4c3a9480",
), { name: "Ed448" } as any, true, ["verify"]);
const signature = hex(
  "d4f8f6131770dd46f40867d6fd5d5055de43541f8c5e35abbcd001b32a89f7d2151f7647f11d8ca2ae279fb842d607217fce6e042f6815ea000c85741de5c8da1144a6a1aba7f96de42505d7a7298524fda538fccbbb754f578c1cad10d54d0d5428407e85dcbc98a49155c13764e66c3c00",
);
for (const context of [new Uint8Array([0x66, 0x6f, 0x6f]), new Uint8Array([0x66, 0x6f]), undefined]) {
  await attempt("rfc 8032 Ed448", () => subtle.verify({ name: "Ed448", context } as any, key, signature, new Uint8Array([3])));
}
