// The global crypto object works however a program reaches it.
const bytes = new Uint8Array(16);
const hex = (b: ArrayBuffer) => Buffer.from(b).toString("hex").slice(0, 16);

const { subtle } = globalThis.crypto;
const key = await subtle.importKey("raw", bytes, "AES-GCM", true, ["encrypt"]);
console.log(key.type, key.algorithm.name, key.usages.join());
console.log(hex(await subtle.digest("SHA-256", bytes)));

class Hasher {
  #subtle = globalThis.crypto.subtle;
  async run(data: Uint8Array) {
    return hex(await this.#subtle.digest("SHA-1", data));
  }
}
console.log(await new Hasher().run(bytes));

const c = globalThis.crypto;
console.log(c.randomUUID().length, c.subtle === subtle, c.getRandomValues(new Uint8Array(4)).length);
