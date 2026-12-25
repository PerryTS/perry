import { Readable } from "node:stream";

const bytes = Buffer.from("aé€😀b\u{10ffff}zÿ");
const text = (chunks: string[]) => JSON.stringify(chunks.join(""));
const drain = (stream: Readable) =>
  new Promise<string[]>((resolve) => {
    const out: string[] = [];
    stream.on("data", (chunk) => out.push(chunk));
    stream.on("end", () => resolve(out));
  });

for (const encoding of ["utf8", "utf16le", "base64", "base64url", "hex", "latin1"] as const) {
  // Chunks on both sides of setEncoding(), with a character cut there.
  let same = 0;
  const whole = new Readable({ read() {} });
  whole.setEncoding(encoding);
  whole.push(bytes);
  whole.push(null);
  const want = text(await drain(whole));
  for (let cut = 1; cut < bytes.length; cut++) {
    const stream = new Readable({ read() {} });
    for (const byte of bytes.subarray(0, cut)) stream.push(Buffer.from([byte]));
    stream.setEncoding(encoding);
    stream.push(bytes.subarray(cut));
    stream.push(null);
    if (text(await drain(stream)) === want) same++;
  }
  console.log(encoding, "cut", same, want);

  const paused = new Readable({ read() {} });
  paused.push(bytes.subarray(0, 5));
  paused.setEncoding(encoding);
  const first = paused.read();
  paused.push(bytes.subarray(5));
  paused.push(null);
  console.log(encoding, "read()", JSON.stringify(first), text(await drain(paused)));

  // The end came first: setEncoding() also ends the decoder.
  const ended = new Readable({ read() {} });
  ended.push(bytes.subarray(0, 2));
  ended.push(null);
  ended.setEncoding(encoding);
  console.log(encoding, "ended", text(await drain(ended)));

  // A new encoding starts a new decoder.
  const again = new Readable({ read() {} });
  again.setEncoding("utf8");
  again.push(bytes.subarray(3, 5));
  again.setEncoding(encoding);
  again.push(Buffer.from("xyz"));
  again.push(null);
  console.log(encoding, "again", text(await drain(again)));

  // _read answers at once, and a whole character comes byte by byte.
  let at = 0;
  const pulled = new Readable({
    read() {
      this.push(at < bytes.length ? bytes.subarray(at, ++at) : null);
    },
  });
  pulled.setEncoding(encoding);
  console.log(encoding, "pulled", text(await drain(pulled)));
}
