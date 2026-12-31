import { gzipSync } from "node:zlib";

// A string is no 64-bit integer: the writers throw an error that the program can
// catch, also in a program that names neither the type nor the class of its bytes.
const bytes: any = gzipSync("hello");
const texts = ["7", "", " 0x10 ", "-1", "1.5", "x", "9223372036854775807", "9223372036854775808",
  "-9223372036854775808", "-9223372036854775809", "18446744073709551615", "18446744073709551616",
  "0xffffffffffffffffffffffffffffffffffffffff", "-" + "9".repeat(60)];
function show(label: string, run: () => unknown): void {
  try {
    console.log(label, String(run()));
  } catch (e: any) {
    console.log(label, e.name, e.code, e.message);
  }
}
for (const text of texts) {
  show(`unsigned ${text}`, () => bytes.writeBigUInt64LE(text, 0));
  show(`signed ${text}`, () => bytes[["writeBig", "Int64BE"].join("")](text, 0));
}
