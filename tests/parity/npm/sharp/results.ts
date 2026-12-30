// The promises of an image, by each way a program reaches the package. Every
// value is read inside a function, where the compiler's facts decide what an
// `await` may yield.
//
// The expected output is that of the npm package 0.35.3, which the parity
// fixtures do not install.
//
// @covers
// crates/perry-ext-sharp/src/exports.rs:
//   - js_sharp_install_exports
import sharp from "sharp";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const folder = mkdtempSync(join(tmpdir(), "sharp-results-"));
const image = await sharp({ create: { width: 8, height: 4, channels: 3, background: { r: 16, g: 32, b: 48 } } }).png().toBuffer();

class Photos {
  make: any = sharp;
}

const getMake = (): any => sharp;
const table: any = { sharp, list: [sharp] };

async function encoded(make: any) {
  const bytes = await make(image).png().toBuffer();
  return Buffer.isBuffer(bytes);
}

async function described(make: any) {
  const metadata = await make(image).metadata();
  return `${metadata.format} ${metadata.width}x${metadata.height}`;
}

async function written(make: any) {
  const info = await make(image).png().toFile(join(folder, "out.png"));
  return `${info.format} ${info.width}x${info.height}`;
}

async function chained(make: any) {
  const width = await make(image).metadata().then((metadata: any) => metadata.width);
  const bytes = await make(image).png().toBuffer().then((data: Buffer) => data);
  return `${width} ${Buffer.isBuffer(bytes)}`;
}

async function together(make: any) {
  const [bytes, metadata] = await Promise.all([make(image).png().toBuffer(), make(image).metadata()]);
  return `${Buffer.isBuffer(bytes)} ${metadata.height}`;
}

async function refused(make: any) {
  const wrong = Buffer.from("not an image");
  const error = await make(wrong).metadata().catch((reason: any) => reason);
  try {
    return await make(wrong).png().toBuffer();
  } catch (reason: any) {
    return `${error instanceof Error} ${reason instanceof Error}`;
  }
}

async function direct() {
  const bytes = await sharp(image).png().toBuffer();
  const metadata = await sharp(bytes).metadata();
  const info = await sharp(bytes).png().toFile(join(folder, "direct.png"));
  return `${metadata.width} ${info.height}`;
}

async function imported() {
  const namespace = await import("sharp");
  return namespace.default;
}

async function destructured() {
  const { default: make } = await import("sharp");
  return make;
}

const importedThen = () => import("sharp").then((namespace) => namespace.default);

console.log("direct", await direct());
for (const [label, make] of [
  ["variable", sharp],
  ["field", new Photos().make],
  ["returned", getMake()],
  ["object", table.sharp],
  ["array", table.list[0]],
  ["import()", await imported()],
  ["import(), destructured", await destructured()],
  ["import().then", await importedThen()],
] as [string, any][]) {
  console.log(label, await encoded(make), await described(make), await written(make));
  console.log(" ", await chained(make), await together(make), await refused(make));
}
rmSync(folder, { recursive: true });
