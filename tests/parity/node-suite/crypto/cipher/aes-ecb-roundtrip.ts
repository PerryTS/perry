import * as crypto from "node:crypto";
import { Buffer } from "node:buffer";

for (const [algorithm, key] of [
  ["aes-128-ecb", Buffer.alloc(16, 1)],
  ["aes-192-ecb", Buffer.alloc(24, 2)],
  ["aes-256-ecb", Buffer.alloc(32, 3)],
] as const) {
  const plaintext = Buffer.from(`ecb plaintext ${algorithm}`);
  const cipher = crypto.createCipheriv(algorithm, key, null);
  const ciphertext = Buffer.concat([cipher.update(plaintext), cipher.final()]);
  const decipher = crypto.createDecipheriv(algorithm, key, null);
  const decrypted = Buffer.concat([decipher.update(ciphertext), decipher.final()]);
  console.log(`${algorithm} ciphertext length:`, ciphertext.length);
  console.log(`${algorithm} roundtrip:`, decrypted.equals(plaintext));
}

// FIPS-197, appendix C.1 to C.3.
const block = Buffer.from("00112233445566778899aabbccddeeff", "hex");
for (const [size, expected] of [
  [16, "69c4e0d86a7b0430d8cdb78070b4c55a"],
  [24, "dda97ca4864cdfe06eaf70a0ec0d7191"],
  [32, "8ea2b7ca516745bfeafc49904b496089"],
] as [number, string][]) {
  const key = Buffer.from(Array.from({ length: size }, (_, i) => i));
  const seal = (data: Buffer) => {
    const c = crypto.createCipheriv(`aes-${size * 8}-ecb`, key, null).setAutoPadding(false);
    return Buffer.concat([c.update(data), c.final()]);
  };
  const open = (data: Buffer) => {
    const d = crypto.createDecipheriv(`aes-${size * 8}-ecb`, key, null).setAutoPadding(false);
    return Buffer.concat([d.update(data), d.final()]);
  };
  const text = seal(block).toString("hex");
  console.log("fips-197", size, text, text === expected, open(Buffer.from(expected, "hex")).equals(block));
  // Many blocks in one call are the blocks one by one.
  const many = Buffer.from(Array.from({ length: 21 * 16 }, (_, i) => (i * 7) & 255));
  const single = Buffer.concat(Array.from({ length: 21 }, (_, i) => seal(many.subarray(i * 16, i * 16 + 16))));
  console.log("blocks", size, seal(many).equals(single), open(single).equals(many));
}
