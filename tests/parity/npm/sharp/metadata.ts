// `metadata()` describes the input: its EXIF orientation, its pages and its
// size as stored, before the steps of the pipeline.
//
// The expected output is that of the npm package 0.35.3, which the parity
// fixtures do not install.
//
// @covers
// crates/perry-ext-sharp/src/metadata.rs:
//   - js_sharp_metadata
import sharp from "sharp";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const animatedGif = Buffer.from("R0lGODlhEAAMAIAAAExpcQAAACH/C05FVFNDQVBFMi4wAwEBAAAh+QQFCgAAACwAAAAAEAAMAAACDIyPqcvtD6OctNprCgAh+QQFFAAAACwAAAAAEAAMAIBMaXFaWloCDIyPqcvtD6OctNprCgAh+QQFHgAAACwAAAAAEAAMAIBMaXG0tLQCDIyPqcvtD6OctNprCgA7", "base64");
const stillGif = Buffer.from("R0lGODlhEAAMAIAAAExpccgePCH5BAUAAAAALAAAAAAQAAwAAAIMjI+py+0Po5y02msKADs=", "base64");
const animatedWebp = Buffer.from("UklGRswAAABXRUJQVlA4WAoAAAACAAAADwAACwAAQU5JTQYAAAD/////AgBBTk1GMAAAAAAAAAAAAA8AAAsAAGQAAAJWUDggGAAAADABAJ0BKhAADAABQCYlpAADcAD+/TZoAEFOTUYwAAAAAAAAAAAADwAACwAAyAAAAFZQOCAYAAAANAEAnQEqEAAMAAAAJiWkAANwAP7wT8AAQU5NRjAAAAAAAAAAAAAPAAALAAAsAQAAVlA4IBgAAAA0AQCdASoQAAwAAAAmJaQAA3AA/vGwAAA=", "base64");
// Written by sharp: orientation 6, with the prefix `Exif\0\0` in the chunk.
const turnedWebp = Buffer.from("UklGRvYCAABXRUJQVlA4WAoAAAAoAAAABQAAAwAASUNDUOABAAAAAAHgbGNtcwQgAABtbnRyUkdCIFhZWiAH4gADABQACQAOAB1hY3NwTVNGVAAAAABzYXdzY3RybAAAAAAAAAAAAAAAAAAA9tYAAQAAAADTLWhhbmR56b9WWj4BtoMjhVVG90+qAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAApkZXNjAAAA/AAAACRjcHJ0AAABIAAAACJ3dHB0AAABRAAAABRjaGFkAAABWAAAACxyWFlaAAABhAAAABRnWFlaAAABmAAAABRiWFlaAAABrAAAABRyVFJDAAABwAAAACBnVFJDAAABwAAAACBiVFJDAAABwAAAACBtbHVjAAAAAAAAAAEAAAAMZW5VUwAAAAgAAAAcAHMAUgBHAEJtbHVjAAAAAAAAAAEAAAAMZW5VUwAAAAYAAAAcAEMAQwAwAABYWVogAAAAAAAA9tYAAQAAAADTLXNmMzIAAAAAAAEMPwAABd3///MmAAAHkAAA/ZL///uh///9ogAAA9wAAMBxWFlaIAAAAAAAAG+gAAA48gAAA49YWVogAAAAAAAAYpYAALeJAAAY2lhZWiAAAAAAAAAkoAAAD4UAALbEcGFyYQAAAAAAAwAAAAJmaQAA8qcAAA1ZAAAT0AAACltWUDggLgAAAPABAJ0BKgYABAABQCYloAJ0ugH4AATIAAD+rhf/NgQM0Ppg/9Js8TZ4mz45gABFWElGugAAAEV4aWYAAElJKgAIAAAABgASAQMAAQAAAAYAAAAaAQUAAQAAAFYAAAAbAQUAAQAAAF4AAAAoAQMAAQAAAAIAAAATAgMAAQAAAAEAAABphwQAAQAAAGYAAAAAAAAAOGMAAOgDAAA4YwAA6AMAAAYAAJAHAAQAAAAwMjEwAZEHAAQAAAABAgMAAKAHAAQAAAAwMTAwAaADAAEAAAD//wAAAqAEAAEAAAAGAAAAA6AEAAEAAAAEAAAAAAAAAA==", "base64");
const canvas = (channels: 3 | 4) =>
  sharp({ create: { width: 60, height: 40, channels, background: { r: 200, g: 100, b: 50, alpha: 0.5 } } });

/** A JPEG with an EXIF block that has only the orientation. */
function turned(jpeg: Buffer, orientation: number) {
  const exif = Buffer.from("ffe1002245786966000049492a0008000000010012010300010000000000000000000000", "hex");
  exif[28] = orientation;
  return Buffer.concat([jpeg.subarray(0, 2), exif, jpeg.subarray(2)]);
}

async function show(label: string, image: any) {
  const m = await image.metadata();
  console.log(label, m.format, m.mediaType, `${m.width}x${m.height}`, m.space, m.channels, m.depth, m.hasAlpha);
  console.log("  orientation", m.orientation, "pages", m.pages, "upright", JSON.stringify(m.autoOrient));
  console.log("  own", "orientation" in m, "pages" in m, "size" in m);
}

const jpeg = await canvas(3).jpeg().toBuffer();
await show("jpeg", sharp(jpeg));
for (const orientation of [1, 3, 6, 8]) {
  await show(`jpeg, orientation ${orientation}`, sharp(turned(jpeg, orientation)));
}
await show("png", sharp(await canvas(3).png().toBuffer()));
await show("png with alpha", sharp(await canvas(4).png().toBuffer()));
await show("webp", sharp(await canvas(3).webp().toBuffer()));
await show("webp, orientation 6", sharp(turnedWebp));
const upright = await sharp(await sharp(turnedWebp).rotate().png().toBuffer()).metadata();
console.log("webp, turned", `${upright.width}x${upright.height}`, upright.orientation);
await show("animated webp", sharp(animatedWebp));
await show("animated gif", sharp(animatedGif));
await show("still gif", sharp(stillGif));
await show("after a pipeline", sharp(turned(jpeg, 6)).rotate().resize(10));

const folder = mkdtempSync(join(tmpdir(), "sharp-metadata-"));
const file = join(folder, "photo.png");
writeFileSync(file, turned(jpeg, 6));
await show("a file with a wrong name", sharp(file));
rmSync(folder, { recursive: true });
