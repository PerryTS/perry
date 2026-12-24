// A TextEncoderStream keeps a high surrogate at the end of a chunk for the next
// one; a surrogate without its pair is one U+FFFD, at the end of the stream too.
async function encode(...chunks: any[]) {
  const stream = new TextEncoderStream();
  const writer = stream.writable.getWriter();
  for (const chunk of chunks) writer.write(chunk);
  writer.close();
  const out: number[][] = [];
  for await (const bytes of stream.readable as any) out.push([...bytes]);
  return JSON.stringify(out);
}

const cases: any[][] = [
  ["a\ud83d", "\ude00b"], ["\ud83d"], ["\ude00"], ["a\ud83d", "b"], ["\ud83d", "\ud83d", "\ude00"],
  ["\ud83d", "", "\ude00"], ["a\ud83d", ""], ["", "a"], [""], ["\ud83d\ude00"], ["x\ude00\ud83dy"],
  ["\u00e9\ud83d", "\ude00\u00e9"], ["\ud55c", "\ud7ff\ue000"], [1, null, undefined],
  ["\ud83d", "\ude00\ud83d", "\ude00"],
];
for (const chunks of cases) console.log(JSON.stringify(chunks), await encode(...chunks));
