import { StringDecoder } from "node:string_decoder";

// A byte that cannot continue a held sequence ends it and is decoded itself.
const cases = [
  [[0xe2], [0x41, 0x42]],
  [[0xe2, 0x82], [0x41]],
  [[0xf0], [0x41, 0x42, 0x43]],
  [[0xf0, 0x9f], [0xc3], [0xa9]],
  [[0xf0, 0x9f, 0x98], [0xe2, 0x82, 0xac]],
  [[0xe0], [0x80], [0x80]],
  [[0xe0, 0x80]],
  [[0xf4, 0x90, 0x80]],
];
for (const chunks of cases) {
  const decoder = new StringDecoder("utf8");
  const parts = chunks.map((chunk) => decoder.write(Buffer.from(chunk)));
  console.log(JSON.stringify(chunks), JSON.stringify([...parts, decoder.end()]));
}

// Every pair and triple of these bytes, one byte per write.
const bytes = [0x41, 0x80, 0x9f, 0xa0, 0xc3, 0xe0, 0xe2, 0xed, 0xf0, 0xf4, 0xff];
for (const first of bytes) {
  const row: string[] = [];
  for (const second of bytes) {
    for (const third of bytes) {
      const decoder = new StringDecoder("utf8");
      let text = "";
      for (const byte of [first, second, third, 0x42]) text += decoder.write(Buffer.from([byte]));
      row.push(text + decoder.end());
    }
  }
  console.log(first.toString(16), JSON.stringify(row));
}
