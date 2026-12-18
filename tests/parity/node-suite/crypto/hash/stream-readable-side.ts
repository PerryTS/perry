// Hash / Hmac / Mac are LazyTransform streams (#15736): end() pushes the
// digest to the readable side before it returns, so 'readable' / read() /
// 'data' see it synchronously, as node's _flush does.
import { createHash, createHmac, createMac } from "node:crypto";
import { PassThrough } from "node:stream";

const tick = () => new Promise<void>((resolve) => setImmediate(resolve));
const hex = (value: any) => (value == null ? String(value) : Buffer.from(value).toString("hex").slice(0, 16));
const watch = (label: string, stream: any) => {
  stream.on("data", (chunk: any) => console.log(label, "data", hex(chunk)));
  for (const event of ["end", "finish", "close"]) stream.on(event, () => console.log(label, event));
  stream.on("error", (error: any) => console.log(label, "error", error.code, error.message));
};

// The issue's program.
const h = createHash("sha256");
h.on("readable", () => console.log("readable:", hex(h.read())));
h.end("abc");
const m = createHmac("sha256", "k");
m.on("data", (d: Buffer) => console.log("data", hex(d)));
m.end("abc");
console.log("after end()");
await tick();

// read() without listeners, and the readable state around end().
{
  const hash = createHash("sha256");
  console.log("before end:", hash.readableLength, hash.writable, hash.readableEnded);
  console.log("write returns:", hash.write("ab"));
  hash.end("c");
  console.log("after end:", hash.readableLength, hash.writableEnded);
  console.log("read:", hex(hash.read()), "then", hash.read());
}
await tick();

// setEncoding applies to the readable side.
{
  const hash = createHash("md5").setEncoding("hex");
  hash.end("abc");
  console.log("encoded read:", hash.read());
  const base64 = createHash("sha256").setEncoding("base64");
  base64.end("abc");
  console.log("base64 read:", base64.read());
}
await tick();

// Writes are chunked updates; event order of a full stream.
{
  const hash = createHash("sha1");
  watch("sha1", hash);
  hash.write("a");
  hash.write(Buffer.from("b"));
  hash.end("c");
  console.log("sha1 end returned");
}
await tick();

// end() after digest() still pushes the digest; digest() after end() returns it once.
{
  const hash = createHash("sha256").update("abc");
  console.log("digest:", hash.digest("hex").slice(0, 16));
  watch("digest-then-end", hash);
  hash.end();
}
await tick();
{
  const hash = createHash("sha256");
  hash.end("abc");
  console.log("digest after end:", hash.digest("hex").slice(0, 16));
  try {
    hash.digest();
  } catch (error: any) {
    console.log("second digest:", error.code);
  }
}
await tick();
{
  const hash = createHash("sha256");
  hash.end("abc");
  try {
    hash.update("x");
  } catch (error: any) {
    console.log("update after end:", error.code);
  }
}
await tick();

// A write after digest() is an 'error' event from the native update.
{
  const hash = createHash("sha256");
  hash.digest();
  watch("write-after-digest", hash);
  console.log("write after digest returns:", hash.write("x"));
}
await tick();

// Hmac: end() finalizes it; after digest() its stream ends with no data.
{
  const hmac = createHmac("sha256", "k");
  watch("hmac", hmac);
  hmac.end("abc");
  console.log("hmac digest after end:", JSON.stringify(hmac.digest("hex")));
  try {
    hmac.update("x");
  } catch (error: any) {
    console.log("hmac update after end:", error.code);
  }
}
await tick();
{
  const hmac = createHmac("sha256", "k").update("abc");
  hmac.digest();
  watch("hmac-digest-then-end", hmac);
  hmac.end();
}
await tick();

// Mac: the tag is the stream's output; a write after final() is an 'error'.
{
  const mac = createMac("hmac", Buffer.alloc(32), { digest: "sha256" });
  mac.on("readable", () => console.log("mac readable:", hex(mac.read())));
  mac.end("abc");
  console.log("mac end returned");
  try {
    mac.final();
  } catch (error: any) {
    console.log("final after end:", error.code);
  }
}
await tick();
{
  const mac = createMac("hmac", Buffer.alloc(32), { digest: "sha256" });
  mac.final();
  watch("mac-write-after-final", mac);
  console.log("mac write after final returns:", mac.write("x"));
}
await tick();

// pipe() into a PassThrough carries the digest.
{
  const out = new PassThrough();
  const chunks: Buffer[] = [];
  out.on("data", (chunk: Buffer) => chunks.push(chunk));
  const done = new Promise<void>((resolve) => out.on("end", resolve));
  const hash = createHash("sha256");
  hash.pipe(out);
  hash.end("abc");
  await done;
  console.log("piped:", hex(Buffer.concat(chunks)));
}

// destroy() keeps the digest state, as node's native handle does.
{
  const hash = createHash("sha256");
  hash.destroy();
  console.log("digest after destroy:", hash.digest("hex").slice(0, 16));
}
