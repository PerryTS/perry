// An upload as sites handle it: a multipart request, the package from a
// dynamic import, and one chain that turns, shrinks and encodes the photo.
//
// The expected output is that of the npm package 0.35.3, which the parity
// fixtures do not install.
//
// @covers
// crates/perry-ext-sharp/src/output.rs:
//   - js_sharp_to_buffer
//   - js_sharp_webp
import http from "node:http";

async function shrink(photo: Buffer) {
  const sharp = (await import("sharp")).default;
  const { data, info } = await sharp(photo)
    .rotate()
    .resize({ width: 240, height: 240, fit: "inside", withoutEnlargement: true })
    .webp({ quality: 82 })
    .toBuffer({ resolveWithObject: true });
  const stored = await sharp(data).metadata();
  return {
    info: [info.format, info.width, info.height, info.channels, info.size === data.length],
    stored: [stored.format, stored.width, stored.height, stored.orientation ?? "upright"],
  };
}

const server = http.createServer(async (request, response) => {
  try {
    const form = await new Request("http://localhost/", {
      method: "POST",
      headers: { "content-type": request.headers["content-type"]! },
      body: await body(request),
    }).formData();
    const file = form.get("photo") as File;
    const result = await shrink(Buffer.from(await file.arrayBuffer()));
    response.end(JSON.stringify({ name: file.name, ...result }));
  } catch (error: any) {
    response.statusCode = 422;
    response.end(`${error.name}: ${typeof error.message}`);
  }
});

async function body(request: http.IncomingMessage) {
  const chunks: Buffer[] = [];
  for await (const chunk of request) chunks.push(chunk as Buffer);
  return Buffer.concat(chunks);
}

/** A JPEG with an EXIF block that says "turn by a quarter". */
function turned(jpeg: Buffer) {
  const exif = Buffer.from("ffe1002245786966000049492a0008000000010012010300010000000600000000000000", "hex");
  return Buffer.concat([jpeg.subarray(0, 2), exif, jpeg.subarray(2)]);
}

const { default: sharp } = await import("sharp");
const make = (width: number, height: number) =>
  sharp({ create: { width, height, channels: 3, background: { r: 200, g: 100, b: 50 } } });

await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const { port } = server.address() as { port: number };
for (const [name, bytes] of [
  ["wide.png", await make(300, 20).png().toBuffer()],
  ["phone.jpg", turned(await make(300, 200).jpeg().toBuffer())],
  ["small.jpg", await make(30, 20).jpeg().toBuffer()],
  ["broken.jpg", Buffer.from("not an image")],
] as [string, Buffer][]) {
  const form = new FormData();
  form.append("photo", new File([bytes], name));
  const reply = await fetch(`http://127.0.0.1:${port}/`, { method: "POST", body: form });
  console.log(name, reply.status, await reply.text());
}
server.close();

for (const [label, run] of [
  ["jpeg quality", () => make(4, 4).jpeg({ quality: 0 })],
  ["webp quality", () => make(4, 4).webp({ quality: 101 })],
  ["avif quality", () => make(4, 4).avif({ quality: "high" as any })],
] as [string, () => unknown][]) {
  try {
    run();
    console.log(label, "taken");
  } catch (error: any) {
    console.log(label, error.name, error.message);
  }
}
const plain = await make(4, 4).jpeg({ quality: 90 }).toBuffer({ resolveWithObject: false });
console.log("bytes only", Buffer.isBuffer(plain));
const alpha = sharp({ create: { width: 4, height: 4, channels: 4, background: { r: 1, g: 2, b: 3, alpha: 0.5 } } });
const { info } = await alpha.jpeg().toBuffer({ resolveWithObject: true });
console.log("alpha in a jpeg", info.format, info.channels, info.hasAlpha);
for (const format of ["webp", "avif"] as const) {
  const gray = await make(4, 4).grayscale()[format]().toBuffer({ resolveWithObject: true });
  const grayAlpha = await alpha.grayscale()[format]().toBuffer({ resolveWithObject: true });
  console.log(`gray ${format}`, gray.info.channels, gray.info.hasAlpha, grayAlpha.info.channels, grayAlpha.info.hasAlpha);
}

async function withObject(tools: { sharp: any }) {
  const input = await tools.sharp(plain).png().toBuffer();
  const { data, info: held } = await tools.sharp(input).webp().toBuffer({ resolveWithObject: true });
  const width = await tools.sharp(data).png().toBuffer({ resolveWithObject: true }).then((result: any) => result.info.width);
  const reason = await tools.sharp(Buffer.from("no")).toBuffer({ resolveWithObject: true }).catch((error: any) => error);
  return `${Buffer.isBuffer(data)} ${held.format} ${width} ${reason instanceof Error}`;
}
console.log("with an object, inside a function", await withObject({ sharp }));
