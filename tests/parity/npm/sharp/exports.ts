// The export of `sharp` is one function with members, whichever way a program
// reaches it, and an image keeps its methods where its static type is lost.
//
// The expected output is that of the npm package 0.35.3, which the parity
// fixtures do not install.
//
// @covers
// crates/perry-ext-sharp/src/exports.rs:
//   - js_sharp_install_exports
import sharp from "sharp";
import * as namespace from "sharp";
import { default as named } from "sharp";
import { createRequire } from "node:module";

const image = await sharp({ create: { width: 8, height: 4, channels: 3, background: { r: 16, g: 32, b: 48 } } }).png().toBuffer();

async function show(label: string, run: () => any) {
  try {
    console.log(label, await run());
  } catch (error: any) {
    console.log(label, "threw", error.name, error.message);
  }
}

async function size(value: any) {
  const { width, height, format } = await sharp(await value.resize(4).png().toBuffer()).metadata();
  return `${format} ${width}x${height}`;
}

const members = namespace as any;
await show("types", () => [typeof sharp, typeof named, typeof members, typeof members.default]);
await show("identity", () => [named === sharp, members.default === sharp]);
await show("direct", () => size(sharp(image)));
await show("named", () => size(named(image)));
await show("namespace", () => size(members.default(image)));
await show("returned", () => { const get = () => sharp; return size(get()(image)); });
await show("in an object", () => { const tools = { sharp }; return size(tools.sharp(image)); });
await show("as an argument", () => ((make: any) => size(make(image)))(sharp));
await show("call", () => size((sharp as any).call(null, image)));
await show("apply", () => size((sharp as any).apply(null, [image])));
await show("dynamic import", async () => {
  const loaded: any = await import("sharp");
  return [typeof loaded.default, loaded.default === sharp, await size((loaded.default ?? loaded)(image))];
});
await show("default of a dynamic import", async () => {
  const make = (await import("sharp")).default;
  return size(make(image));
});
await show("require", () => {
  const make = createRequire(import.meta.url)("sharp");
  return size(make(image));
});
await show("kernel", () => Object.keys(sharp.kernel).join());
await show("fit", () => JSON.stringify(sharp.fit));
await show("gravity", () => JSON.stringify(sharp.gravity));
await show("strategy", () => JSON.stringify(sharp.strategy));
await show("cache", () => JSON.stringify(sharp.cache(false)));
await show("concurrency", () => [sharp.concurrency(2), sharp.concurrency()]);
await show("a wrong concurrency", () => sharp.concurrency(1.5));
await show("version", () => sharp.versions.sharp);
await show("held image", async () => {
  const held: any = { list: [sharp(image)] };
  return [await size(held.list[0]), typeof held.list[0].resize, typeof held.list[0].nothing];
});
