// Node reads the low byte of each UTF-16 unit of a base64 text.
import { Buffer } from "node:buffer";
import { createHash } from "node:crypto";

const texts = [
  "界abcd", "\u0141abcd", "\u0100abcd", "ab\u013dcd", "ab=cd\u0141", "\u012dabc\u015f",
  "😀abcd", "😀x, 界y ".repeat(3), "éabcd", "ab cd\u0100ef gh", "\ud800abcd", "\u0100",
];
for (const text of texts) {
  const target = Buffer.alloc(8, 1);
  const written = target.write(text, "base64");
  console.log(
    JSON.stringify(text),
    Buffer.from(text, "base64").toString("hex"),
    Buffer.from(text, "base64url").toString("hex"),
    written,
    target.toString("hex"),
    createHash("md5").update(text, "base64").digest("hex"),
  );
}
