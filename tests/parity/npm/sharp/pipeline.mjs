// The npm original with its own addon and libvips: formats, streams, errors, and many
// images at once.
import sharp from "sharp";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
const d = path.join(fs.mkdtempSync(path.join(os.tmpdir(), "s-")), "año nuevo");
fs.mkdirSync(d);
const f = path.join(d, "ñ 1.png");
console.log(
  await sharp({
    create: { width: 60, height: 40, channels: 4, background: { r: 10, g: 20, b: 30, alpha: 0.5 } },
  })
    .withMetadata({ orientation: 3 })
    .png()
    .toFile(f),
);
for (const k of ["jpeg", "png", "webp", "avif", "gif", "tiff"]) {
  const b = await sharp(f)[k]().toBuffer();
  const m = await sharp(b).metadata();
  console.log(k, m.format, m.width, m.height, m.hasAlpha);
}
const { data, info } = await sharp(f)
  .extract({ left: 1, top: 2, width: 9, height: 8 })
  .flop()
  .greyscale()
  .raw()
  .toBuffer({ resolveWithObject: true });
console.log(info, data.length, data.subarray(0, 8));
await new Promise((r) =>
  sharp(f)
    .resize({ width: 7, height: 7, fit: "cover" })
    .toBuffer((e, b, i) => {
      console.log("cb", e, i.width, i.height, b.length > 0);
      r();
    }),
);
await new Promise((r) => {
  const o = [];
  fs.createReadStream(f)
    .pipe(sharp().resize(5).png())
    .on("data", (c) => o.push(c))
    .on("end", async () => {
      console.log("stream", (await sharp(Buffer.concat(o)).metadata()).width);
      r();
    });
});
for (const g of [
  () => sharp(path.join(d, "none.png")).toBuffer(),
  () => sharp(f).extract({ left: 99, top: 0, width: 9, height: 9 }).toBuffer(),
  async () => sharp(f).resize(-1),
  async () => sharp(3),
  async () => sharp(f).toFormat("nope"),
])
  try {
    await g();
    console.log("no error");
  } catch (e) {
    console.log(e.name, e.message.replace(d, ""));
  }
let n = 0;
for (let i = 0; i < 100; i++)
  n += (
    await sharp(f)
      .resize(1 + (i % 9))
      .raw()
      .toBuffer({ resolveWithObject: true })
  ).info.width;
console.log(n);
console.log(
  (
    await Promise.all(
      Array.from({ length: 200 }, (_, i) =>
        sharp(f)
          .resize(i + 1)
          .toBuffer({ resolveWithObject: true }),
      ),
    )
  ).reduce((a, x) => a + x.info.width, 0),
);
console.log(typeof sharp.versions.vips, sharp.cache(false).memory.max, sharp.concurrency(1));
fs.rmSync(path.dirname(d), { recursive: true });
