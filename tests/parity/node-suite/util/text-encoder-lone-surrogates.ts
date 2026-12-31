// Half of a surrogate pair encodes as EF BF BD.
const hex = (bytes: Uint8Array) => Buffer.from(bytes).toString("hex");
const texts = ["a\ud83db", "\ud83d", "\ude00", "\ude00\ud83d", "é\ud83d\ud83d\ude00", "\ud83d\ude00", "plain"];
const encoder = new TextEncoder();
for (const text of texts) {
  const into = new Uint8Array(8);
  const { read, written } = encoder.encodeInto(text, into);
  console.log(hex(encoder.encode(text)), hex(into), read, written);
  console.log(hex(Buffer.from(text)), Buffer.byteLength(text));
}
