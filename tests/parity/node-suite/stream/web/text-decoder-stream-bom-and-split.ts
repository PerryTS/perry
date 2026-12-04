async function decode(chunks: number[][], options?: TextDecoderOptions) {
  const source = new ReadableStream<Uint8Array>({
    start(controller) {
      for (const chunk of chunks) controller.enqueue(new Uint8Array(chunk));
      controller.close();
    },
  });
  const parts: string[] = [];
  for await (const part of source.pipeThrough(new TextDecoderStream("utf-8", options))) parts.push(part);
  return JSON.stringify(parts.join(""));
}

const bom = [0xef, 0xbb, 0xbf];
console.log("leading bom", await decode([[...bom, 0x78]]));
console.log("bom split across chunks", await decode([[0xef, 0xbb], [0xbf, 0x78]]));
console.log("bom kept with ignoreBOM", await decode([[...bom, 0x78]], { ignoreBOM: true }));
console.log("only the first bom", await decode([[...bom], [...bom, 0x78]]));
console.log("bom after text", await decode([[0x78, ...bom]]));
console.log("invalid then split sequence", await decode([[0xff, 0xe2], [0x82, 0xac]]));
console.log("truncated at end", await decode([[0x61, 0xe2, 0x82]]));
try {
  await decode([[0x61, 0xe2, 0x82]], { fatal: true });
} catch (e: any) {
  console.log("fatal truncated", e.name, e.code);
}
console.log("fatal bom", await decode([[...bom, 0x79]], { fatal: true }));
