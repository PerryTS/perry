// HWS absent: brotli::|miniz_oxide::deflate::|js_stream_web_compression_stream_new|js_stream_web_decompression_stream_new|js_stdlib_install_streams_compression
// Web streams without CompressionStream/DecompressionStream: the streams
// install must not reach the compression constructors, whose codec match
// keeps the Brotli encoder (~820 KB) and the deflate encoders linked.
async function main() {
  const upper = new TransformStream<string, string>({
    transform(chunk, controller) {
      controller.enqueue(chunk.toUpperCase());
    },
  });
  const source = new ReadableStream<string>({
    start(controller) {
      controller.enqueue("hello ");
      controller.enqueue("world");
      controller.close();
    },
  });
  const reader = source.pipeThrough(upper).getReader();
  let text = "";
  while (true) {
    const next = await reader.read();
    if (next.done) break;
    text += next.value;
  }
  console.log(text);
}
main();
