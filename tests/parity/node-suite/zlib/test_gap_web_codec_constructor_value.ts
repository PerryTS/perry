// Passing the constructor through a parameter exercises [[Construct]].
function make(C: any, ...args: any[]) {
  return new C(...args);
}

const bytes = new Uint8Array([0, 1, 128, 255]);
const pass = make(TransformStream);
const input = new Response(bytes).body!.pipeThrough(pass);
console.log("identity", input === pass.readable);
const encoder = make(CompressionStream, "gzip");
const zipped = input.pipeThrough(encoder);
console.log("compression", zipped === encoder.readable);
const decoder = make(DecompressionStream, "gzip");
const output = zipped.pipeThrough(decoder);
console.log("decompression", output === decoder.readable);
console.log("bytes", new Uint8Array(await new Response(output).arrayBuffer()).join(","));
