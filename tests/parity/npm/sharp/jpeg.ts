// JPEG files: what becomes of an alpha channel, how large the output is, and
// the colours of a file with four inks (CMYK).
//
// Encoders and colour engines differ in the last digits, so sizes and colours
// are compared with those of the npm package 0.35.3 within a margin. The
// expected output is that of the package, which the parity fixtures do not
// install.
//
// @covers
// crates/perry-ext-sharp/src/output.rs:
//   - js_sharp_jpeg
// crates/perry-ext-sharp/src/lib.rs:
//   - js_sharp_from_input
import sharp from "sharp";
import { crc32, deflateSync, inflateSync } from "node:zlib";

type Pixels = { width: number; channels: number; at(x: number, y: number): number[] };

/** A PNG of 8 bits per channel, from a function of the place. */
function encodePng(width: number, height: number, channels: 3 | 4, colour: (x: number, y: number) => number[]) {
  const rows = Buffer.alloc((width * channels + 1) * height);
  let at = 0;
  for (let y = 0; y < height; y++) {
    at++;
    for (let x = 0; x < width; x++) for (const value of colour(x, y)) rows[at++] = value;
  }
  const chunk = (type: string, data: Buffer) => {
    const out = Buffer.alloc(data.length + 12);
    out.writeUInt32BE(data.length, 0);
    out.write(type, 4, "latin1");
    data.copy(out, 8);
    out.writeUInt32BE(crc32(out.subarray(4, data.length + 8)), data.length + 8);
    return out;
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header[8] = 8;
  header[9] = channels === 4 ? 6 : 2;
  return Buffer.concat([
    Buffer.from("89504e470d0a1a0a", "hex"),
    chunk("IHDR", header), chunk("IDAT", deflateSync(rows)), chunk("IEND", Buffer.alloc(0)),
  ]);
}

/** The pixels of a PNG of 8 bits per channel. */
function decodePng(png: Buffer): Pixels {
  const width = png.readUInt32BE(16);
  const height = png.readUInt32BE(20);
  const channels = [1, 0, 3, 0, 2, 0, 4][png[25]];
  const parts: Buffer[] = [];
  for (let at = 8; at < png.length; at += png.readUInt32BE(at) + 12) {
    if (png.toString("latin1", at + 4, at + 8) === "IDAT") parts.push(png.subarray(at + 8, at + 8 + png.readUInt32BE(at)));
  }
  const rows = inflateSync(Buffer.concat(parts));
  const stride = width * channels;
  const pixels = Buffer.alloc(stride * height);
  for (let y = 0; y < height; y++) {
    const filter = rows[y * (stride + 1)];
    for (let i = 0; i < stride; i++) {
      const left = i < channels ? 0 : pixels[y * stride + i - channels];
      const up = y === 0 ? 0 : pixels[(y - 1) * stride + i];
      const corner = i < channels || y === 0 ? 0 : pixels[(y - 1) * stride + i - channels];
      const guess = left + up - corner;
      const [a, b, c] = [Math.abs(guess - left), Math.abs(guess - up), Math.abs(guess - corner)];
      const paeth = a <= b && a <= c ? left : b <= c ? up : corner;
      pixels[y * stride + i] = rows[y * (stride + 1) + 1 + i] + [0, left, up, (left + up) >> 1, paeth][filter];
    }
  }
  return { width, channels, at: (x, y) => [...pixels.subarray((y * width + x) * channels, (y * width + x + 1) * channels)] };
}

const decoded = async (image: any) => decodePng(await image.png().toBuffer());
const near = (got: number[], want: number[], margin: number) =>
  got.length === want.length && got.every((value, i) => Math.abs(value - want[i]) <= margin) ? "ok" : `${got} for ${want}`;

/** The frame of a JPEG: its kind, and the sampling of each component. */
function frame(jpeg: Buffer) {
  let at = 2;
  while (jpeg[at + 1] < 0xc0 || jpeg[at + 1] > 0xc2) at += 2 + jpeg.readUInt16BE(at + 2);
  const samplings: string[] = [];
  for (let i = 0; i < jpeg[at + 9]; i++) samplings.push(jpeg[at + 11 + 3 * i].toString(16));
  return `${jpeg[at + 1] === 0xc2 ? "progressive" : "sequential"} ${samplings.slice(0, 3)}`;
}

// 1. Alpha.
const half = encodePng(32, 32, 4, (x) => (x < 16 ? [200, 30, 30, 128] : [10, 220, 90, 255]));
const onBlack = await decoded(sharp(await sharp(half).jpeg({ quality: 95 }).toBuffer()));
console.log("alpha to jpeg", onBlack.channels, near(onBlack.at(6, 6), [100, 15, 15], 4), near(onBlack.at(26, 6), [10, 220, 90], 4));
const clear = await decoded(sharp(await sharp(encodePng(16, 16, 4, () => [255, 255, 255, 0])).jpeg().toBuffer()));
console.log("a clear pixel", near(clear.at(8, 8), [0, 0, 0], 1));
const halfGray = encodePng(16, 16, 4, () => [100, 100, 100, 128]);
const gray = await decoded(sharp(await sharp(halfGray).grayscale().jpeg({ quality: 95 }).toBuffer()));
console.log("gray with alpha", near(gray.at(6, 6).slice(0, 1), [50], 2));
for (const format of ["png", "webp", "avif"] as const) {
  const { info } = await sharp(half)[format]().toBuffer({ resolveWithObject: true });
  console.log("alpha to", format, info.channels, info.hasAlpha);
}
const kept = await decoded(sharp(await sharp(half).webp({ lossless: true }).toBuffer()));
console.log("alpha in a webp", near(kept.at(6, 6), [200, 30, 30, 128], 0));

// 2. Size. Waves and grain stand for a photo, boxes for a drawing.
let seed = 1;
const grain = () => (seed = (seed * 48271) % 2147483647) % 13;
const photo = encodePng(400, 300, 3, (x, y) => {
  const light = 120 + 60 * Math.sin(x / 31) * Math.cos(y / 23) + 25 * Math.sin((x + 2 * y) / 7) + grain();
  return [light + 30 * Math.sin(y / 40), light, light - 40 * Math.cos(x / 50)].map((v) => Math.max(0, Math.min(255, Math.round(v))));
});
const drawing = encodePng(400, 300, 3, (x, y) => ((x >> 5) + (y >> 5)) % 3 === 0 ? [210, 40, 40] : (x >> 6) % 2 ? [255, 255, 255] : [30, 90, 200]);
const sizes: Record<string, number[]> = {
  photo: [10690, 17523, 21465, 47163],
  drawing: [1513, 1598, 1621, 1699],
};
for (const [name, image] of [["photo", photo], ["drawing", drawing]] as [string, Buffer][]) {
  for (const [i, quality] of [60, 80, 85, 95].entries()) {
    const jpeg = await sharp(image).jpeg({ quality }).toBuffer();
    const ratio = jpeg.length / sizes[name][i];
    console.log(name, quality, frame(jpeg), ratio > 0.8 && ratio < 1.2 ? "ok" : jpeg.length);
  }
}
const plain = await sharp(photo).jpeg().toBuffer();
const every = await sharp(photo).jpeg({ chromaSubsampling: "4:4:4" }).toBuffer();
const fixed = await sharp(photo).jpeg({ optimiseCoding: false }).toBuffer();
const american = await sharp(photo).jpeg({ optimizeCoding: false } as any).toBuffer();
const stepwise = await sharp(photo).jpeg({ progressive: true }).toBuffer();
console.log("4:4:4", frame(every), every.length > plain.length);
console.log("fixed tables", frame(fixed), fixed.length > plain.length, american.length === fixed.length);
console.log("progressive", frame(stepwise), near((await decoded(sharp(stepwise))).at(200, 150), (await decoded(sharp(plain))).at(200, 150), 2));
for (const options of [{ chromaSubsampling: "4:2:2" }, { chromaSubsampling: 4 }, { progressive: 1 }, { optimiseCoding: "x" }, { quality: 101 }, { progressive: null }] as any[]) {
  try {
    sharp(photo).jpeg(options);
    console.log(JSON.stringify(options), "taken");
  } catch (error: any) {
    console.log(JSON.stringify(options), error.message);
  }
}

// 3. Four inks: paper, black, cyan, magenta, yellow and three mixtures. A file holds
// 255 minus the ink, with and without the marker of Adobe's programs.
const inks = Buffer.from("/9j/7gAOQWRvYmUAZAAAAAAA/9sAQwACAQEBAQECAQEBAgICAgIEAwICAgIFBAQDBAYFBgYGBQYGBgcJCAYHCQcGBggLCAkKCgoKCgYICwwLCgwJCgoK/8AAFAgAIABABEMRAE0RAFkRAEsRAP/EABkAAQEBAQEBAAAAAAAAAAAAAAAKCAkGB//EABQQAQAAAAAAAAAAAAAAAAAAAAD/2gAOBEMATQBZAEsAAD8A7+O/jv47+AACAMAQBgv8AF/iAMAAX+AAAIAwBAGC/wAAF/iAMAAX+IAwAYPZfWuAA1A5fuD7y4Al/feFBDG4ArQdaEPbeAAwey+tcABqBy/cH3lwBL++8KCGNwB//9k=", "base64");
const marker = inks.indexOf("Adobe") - 4;
const plainInks = Buffer.concat([inks.subarray(0, marker), inks.subarray(marker + 16)]);
const ycck = Buffer.from(inks);
ycck[marker + 15] = 2;

/** A profile of four inks: a table with a colour (L, a, b) for each corner. Its
 *  black is a dark gray, which a reader makes black before version 4. */
function inkProfile(version: number) {
  const table = Buffer.alloc(48 + 4 * 256 + 48 + 3 * 256);
  table.write("mft1", 0, "latin1");
  table.set([4, 3, 2], 8);
  for (const i of [12, 28, 44]) table.writeUInt32BE(65536, i);
  for (let i = 0; i < 4 * 256; i++) table[48 + i] = i;
  for (let i = 0; i < 16; i++) {
    const [c, m, y, k] = [i >> 3, (i >> 2) & 1, (i >> 1) & 1, i & 1];
    table.set(k ? [40, 128, 128] : [255 - 70 * c - 90 * m - 12 * y, 128 - 30 * c + 60 * m, 128 - 40 * c + 70 * y], 48 + 1024 + 3 * i);
  }
  for (let i = 0; i < 3 * 256; i++) table[48 + 1024 + 48 + i] = i;
  const tag = (type: string, data: Buffer) => Buffer.concat([Buffer.from(type), Buffer.alloc(4), data]);
  const white = Buffer.alloc(12);
  [0xf6d6, 0x10000, 0xd32d].forEach((value, i) => white.writeUInt32BE(value, 4 * i));
  const text = tag("desc", Buffer.concat([Buffer.from([0, 0, 0, 5]), Buffer.from("inks\0"), Buffer.alloc(78 + 1)]));
  const tags: [string, Buffer][] = [["desc", text], ["cprt", tag("text", Buffer.from("none\0\0\0\0"))], ["wtpt", tag("XYZ ", white)], ["A2B0", table]];
  const index = Buffer.alloc(4 + 12 * tags.length);
  index.writeUInt32BE(tags.length, 0);
  let at = 128 + index.length;
  tags.forEach(([name, data], i) => {
    index.write(name, 4 + 12 * i, "latin1");
    index.writeUInt32BE(at, 8 + 12 * i);
    index.writeUInt32BE(data.length, 12 + 12 * i);
    at += data.length;
  });
  const header = Buffer.alloc(128);
  header.writeUInt32BE(at, 0);
  header[8] = version;
  header.write("prtrCMYKLab ", 12, "latin1");
  header.write("acsp", 36, "latin1");
  white.copy(header, 68);
  return Buffer.concat([header, index, ...tags.map(([, data]) => data)]);
}
function profiled(version: number) {
  const segment = Buffer.concat([Buffer.from([0xff, 0xe2, 0, 0]), Buffer.from("ICC_PROFILE\0\x01\x01", "latin1"), inkProfile(version)]);
  segment.writeUInt16BE(segment.length - 2, 2);
  return Buffer.concat([inks.subarray(0, 2), segment, inks.subarray(2)]);
}

const press = [[255, 255, 255], [20, 5, 0], [0, 153, 227], [234, 0, 128], [255, 240, 0], [183, 186, 190], [218, 133, 90], [58, 107, 140]];
const colours: Record<string, number[][]> = {
  adobe: press,
  "without a marker": press,
  ycck: [[0, 91, 38], [0, 0, 0], [44, 164, 66], [0, 51, 124], [171, 7, 15], [0, 101, 40], [89, 21, 31], [0, 129, 108]],
  "with a profile": [[255, 255, 255], [0, 0, 0], [0, 194, 250], [250, 99, 157], [255, 239, 90], [223, 216, 215], [244, 169, 114]],
  "with a profile of version 4": [[255, 255, 255], [35, 35, 35], [0, 195, 250], [250, 104, 159], [255, 239, 97], [224, 217, 216], [245, 171, 118]],
};
for (const [name, file, margin] of [["adobe", inks, 20], ["without a marker", plainInks, 20], ["ycck", ycck, 20], ["with a profile", profiled(2), 7], ["with a profile of version 4", profiled(4), 7]] as [string, Buffer, number][]) {
  const facts = await sharp(file).metadata();
  const image = await decoded(sharp(file));
  // The last mixture has all four inks: between two corners engines differ.
  const seen = Array.from({ length: colours[name].length }, (_, i) => image.at((i % 4) * 16 + 8, (i >> 2) * 16 + 8));
  console.log(name, facts.space, facts.channels, facts.hasAlpha, image.channels);
  console.log(" ", seen.map((colour, i) => near(colour, colours[name][i], margin)).join("; "));
}
