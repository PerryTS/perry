import { StringDecoder } from "node:string_decoder";

// A string is text already: write() and end() return it as it is, and the
// bytes held back keep waiting. text() starts over from an offset.
for (const encoding of ["utf8", "utf16le", "base64", "base64url", "hex", "latin1", "ascii"] as const) {
  const decoder: any = new StringDecoder(encoding);
  const out = [
    decoder.write(Buffer.from([0xe2])),
    decoder.write("aé\ud800"),
    decoder.lastNeed,
    decoder.write(""),
    decoder.end("xyz"),
    decoder.end(""),
    decoder.write("a longer string than one that is stored inline"),
    decoder.end(),
    decoder.write(Buffer.from([0xe2])),
    decoder.text(Buffer.from("abcdef"), 2),
    decoder.text(Buffer.from("abcdef"), -3),
    decoder.text("abcdef", 4),
    decoder.end(),
  ];
  console.log(encoding, JSON.stringify(out));
}
