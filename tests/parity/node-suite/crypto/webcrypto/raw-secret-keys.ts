// parity-node-argv: --no-warnings
// Every secret algorithm imports and exports "raw-secret"; KMAC has a length.
const subtle: any = crypto.subtle;
const usages = (name: string) =>
  name === "AES-KW" ? ["wrapKey"] : /AES|ChaCha/.test(name) ? ["encrypt"] : /MAC/.test(name) ? ["sign"] : ["deriveBits"];
const names = ["HMAC", "AES-GCM", "AES-CBC", "AES-CTR", "AES-KW", "ChaCha20-Poly1305", "KMAC128", "KMAC256", "HKDF", "PBKDF2"];
for (const name of names) {
  const extractable = !/HKDF|PBKDF2/.test(name);
  for (const format of ["raw", "raw-secret"]) {
    const line = [name, format];
    try {
      const algorithm = name === "HMAC" ? { name, hash: "SHA-256" } : name;
      const key = await subtle.importKey(format, new Uint8Array(32), algorithm, extractable, usages(name));
      line.push(key.type, JSON.stringify(key.algorithm), String(key.algorithm === key.algorithm), String(key.usages === key.usages));
      if (extractable) line.push(String((await subtle.exportKey("raw-secret", key)).byteLength));
    } catch (e: any) {
      line.push(e.name, e.message);
    }
    console.log(...line);
  }
}
for (const length of [undefined, 0, 40, 255, 256]) {
  for (const size of [0, 5, 32]) {
    try {
      const algorithm = length === undefined ? { name: "KMAC256" } : { name: "KMAC256", length };
      const key = await subtle.importKey("raw-secret", new Uint8Array(size), algorithm, true, ["sign"]);
      console.log("KMAC256", length, size, key.algorithm.length);
    } catch (e: any) {
      console.log("KMAC256", length, size, e.name);
    }
  }
}
export {};
