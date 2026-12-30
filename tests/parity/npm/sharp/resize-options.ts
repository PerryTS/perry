// `resize` takes its size as numbers or in one object, computes the output as
// the npm package does, and refuses a value that the package refuses.
//
// The expected output is that of the npm package 0.35.3, which the parity
// fixtures do not install.
//
// @covers
// crates/perry-ext-sharp/src/resize.rs:
//   - js_sharp_resize
import sharp from "sharp";

const make = (width: number, height: number) =>
  sharp({ create: { width, height, channels: 3, background: { r: 200, g: 100, b: 50 } } }).png().toBuffer();
const wide = await make(300, 20);
const photo = await make(60, 40);

async function size(input: Buffer, ...args: any[]) {
  const output = await (sharp(input) as any).resize(...args).png().toBuffer();
  const { width, height, channels } = await sharp(output).metadata();
  return `${width}x${height}x${channels}`;
}

async function show(label: string, input: Buffer, ...args: any[]) {
  try {
    console.log(label, await size(input, ...args));
  } catch (error: any) {
    console.log(label, error.name, error.message);
  }
}

await show("upload", wide, { width: 240, height: 240, fit: "inside", withoutEnlargement: true });
await show("upload, small", photo, { width: 240, height: 240, fit: "inside", withoutEnlargement: true });
await show("no arguments", photo);
await show("width", photo, 30);
await show("height", photo, null, 10);
await show("height only", photo, undefined, 10);
await show("both", photo, 10, 10);
await show("width object", photo, { width: 7 });
await show("height object", photo, { height: 7 });
await show("three arguments", photo, 30, 30, { fit: "inside" });
await show("null and options", photo, null, 30, { withoutEnlargement: true });
for (const fit of ["cover", "contain", "fill", "inside", "outside"]) {
  await show(fit, photo, 25, 25, { fit });
  await show(`${fit}, enlarged`, photo, 90, 90, { fit });
  await show(`${fit}, not enlarged`, photo, 90, 90, { fit, withoutEnlargement: true });
  await show(`${fit}, not reduced`, photo, 25, 25, { fit, withoutReduction: true });
  await show(`${fit}, one side`, photo, { width: 15, fit });
}
await show("transparent border", photo, { width: 20, height: 20, fit: "contain", background: { r: 0, g: 0, b: 0, alpha: 0 } });
for (const background of ["#fff", "white", "#ff000080", "transparent"]) {
  await show(`background ${background}`, photo, { width: 20, height: 20, fit: "contain", background });
}
for (const kernel of Object.values(sharp.kernel)) {
  await show(`kernel ${kernel}`, photo, { width: 20, kernel });
}
for (const position of ["top", "right top", "southwest", "centre", 3, "center"]) {
  await show(`position ${position}`, photo, { width: 20, height: 20, position });
}

await show("zero", photo, 0);
await show("fraction", photo, 1.5);
await show("text", photo, "20");
await show("negative height", photo, 10, -1);
await show("bad width", photo, { width: "20" });
await show("bad height", photo, { height: NaN });
await show("bad fit", photo, { width: 5, fit: "stretch" });
await show("bad kernel", photo, { width: 5, kernel: "sinc" });
await show("bad position", photo, { width: 5, height: 5, position: "middle" });
await show("bad flag", photo, { width: 5, withoutEnlargement: "yes" });
await show("bad reduction flag", photo, { width: 5, withoutReduction: 1 });
await show("bad background", photo, { width: 5, height: 9, fit: "contain", background: 7 });
await show("unknown colour", photo, { width: 5, height: 9, fit: "contain", background: "nocolor" });
