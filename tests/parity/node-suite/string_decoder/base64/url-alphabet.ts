import { StringDecoder } from "node:string_decoder";

// 0xfb 0xff 0xfe encodes to the two characters the alphabets disagree on.
const bytes = Buffer.from([0xfb, 0xff, 0xfe, 0xff, 0xef]);
for (const encoding of ["base64", "base64url"] as const) {
  for (let split = 0; split <= bytes.length; split++) {
    const d = new StringDecoder(encoding);
    console.log(encoding, split, [d.write(bytes.subarray(0, split)), d.write(bytes.subarray(split)), d.end()]);
  }
}
