import crypto from "node:crypto";

// Every update() of an AEAD decipher returns the bytes it was given, and
// final() only checks the tag.
const text = "The quick brown fox jumps over the lazy dog, twice and again.";
for (const [name, keyLength, ivLength] of [
  ["aes-128-gcm", 16, 12],
  ["aes-192-gcm", 24, 16],
  ["aes-256-gcm", 32, 12],
  ["chacha20-poly1305", 32, 12],
] as const) {
  const key = Buffer.alloc(keyLength, 1);
  const iv = Buffer.alloc(ivLength, 2);
  const cipher: any = crypto.createCipheriv(name as any, key, iv, { authTagLength: 16 } as any);
  cipher.setAAD(Buffer.from("aad"));
  const sealed = Buffer.concat([cipher.update(text), cipher.final()]);
  const tag = cipher.getAuthTag();
  for (const change of ["none", "tag", "aad", "no tag"]) {
    const decipher: any = crypto.createDecipheriv(name as any, key, iv, { authTagLength: 16 } as any);
    decipher.setAAD(Buffer.from(change === "aad" ? "AAD" : "aad"));
    const pieces: string[] = [];
    for (let at = 0; at < sealed.length; at += 7) {
      pieces.push(decipher.update(sealed.subarray(at, at + 7)).toString());
    }
    const checked = Buffer.from(tag);
    if (change === "tag") checked[15] ^= 1;
    if (change !== "no tag") decipher.setAuthTag(checked);
    try {
      pieces.push(`[${decipher.final().toString()}]`);
    } catch (e: any) {
      pieces.push(e.message);
    }
    console.log(name, change, JSON.stringify(pieces));
  }
}
