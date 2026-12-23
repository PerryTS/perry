import * as crypto from "node:crypto";

// A decipher created with `authTagLength` refuses to finish without a tag. Only
// chacha20-poly1305 without that option lets the plaintext through, as in Node.
const key = Buffer.alloc(32, 1);
const iv = Buffer.alloc(12, 2);
const outcome = (run: () => any) => {
  try {
    return JSON.stringify(run().toString("latin1"));
  } catch (error: any) {
    return `throws ${error.name} ${error.code} ${error.message}`;
  }
};
const streamed = (decipher: any, data: Buffer): Promise<string> =>
  new Promise((resolve) => {
    const chunks: Buffer[] = [];
    decipher.on("data", (chunk: any) => chunks.push(chunk));
    decipher.on("end", () => resolve(JSON.stringify(Buffer.concat(chunks).toString("latin1"))));
    decipher.on("error", (error: any) => resolve(`error ${error.name} ${error.code} ${error.message}`));
    decipher.end(data);
  });

for (const algorithm of ["chacha20-poly1305", "aes-256-gcm"] as any[]) {
  for (const options of [undefined, {}, { authTagLength: undefined }, { authTagLength: null }, { authTagLength: 16 }, { authTagLength: 12 }] as any[]) {
    const cipher: any = crypto.createCipheriv(algorithm, key, iv, options);
    const data = Buffer.concat([cipher.update("secret"), cipher.final()]);
    const tag = cipher.getAuthTag();
    data[0] ^= 1;
    const label = `${algorithm} ${JSON.stringify(options)}`;
    const create = (): any => crypto.createDecipheriv(algorithm, key, iv, options);
    console.log(label, "final:", outcome(() => {
      const decipher = create();
      return Buffer.concat([decipher.update(data), decipher.final()]);
    }));
    console.log(label, "final only:", outcome(() => create().final()));
    console.log(label, "end:", await streamed(create(), data));
    console.log(label, "wrong data:", await streamed(create().setAuthTag(tag), data));
    data[0] ^= 1;
    console.log(label, "right data:", await streamed(create().setAuthTag(tag), data));
  }
}
