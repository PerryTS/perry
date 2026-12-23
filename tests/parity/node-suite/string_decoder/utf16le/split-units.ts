import { StringDecoder } from "node:string_decoder";

// What each call returns and holds back, for every way to cut these bytes in
// three: a surrogate pair, a lone high surrogate, two in a row, an odd tail.
const inputs = [
  [0x3d, 0xd8, 0x00, 0xde, 0x41, 0x00],
  [0x41, 0x00, 0x3d, 0xd8, 0x42, 0x00],
  [0x3d, 0xd8, 0x3d, 0xd8, 0x00, 0xde],
  [0x00, 0xde, 0x3d, 0xd8, 0x00, 0xde, 0x7f],
];
const state = (d: any) => `${d.lastNeed}/${d.lastTotal}`;
for (const encoding of ["utf16le", "base64", "base64url"] as const) {
  for (const input of inputs) {
    const bytes = Buffer.from(input);
    for (let i = 0; i <= bytes.length; i++) {
      for (let j = i; j <= bytes.length; j++) {
        const d = new StringDecoder(encoding);
        const calls: string[] = [];
        for (const part of [bytes.subarray(0, i), bytes.subarray(i, j), bytes.subarray(j)]) {
          calls.push(d.write(part), state(d));
        }
        calls.push(d.end(), state(d));
        const joined = calls.filter((_, k) => k % 2 === 0).join("");
        console.log(encoding, i, j, JSON.stringify(calls), joined === new StringDecoder(encoding).end(bytes));
      }
    }
  }
}
