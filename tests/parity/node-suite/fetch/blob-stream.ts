const bytes = new Uint8Array([0, 255, 31, 139, 128, 10, 42]);
const blob = new Blob([bytes]);
const stream = blob.stream();
console.log("readable", stream instanceof ReadableStream, stream !== blob.stream());
const reader = stream.getReader();
const first = await reader.read();
console.log("chunk", first.value instanceof Uint8Array, first.value?.join(","));
console.log("done", (await reader.read()).done);
console.log("empty", (await new Blob([]).stream().getReader().read()).done);

const identity = new Blob([bytes]).stream().pipeThrough(new TransformStream());
const copied = await new Response(identity).arrayBuffer();
console.log("identity", new Uint8Array(copied).join(","));

const compressed = blob.stream().pipeThrough(new CompressionStream("gzip"));
const gzip = await new Response(compressed).arrayBuffer();
const decoded = new Blob([gzip]).stream().pipeThrough(new DecompressionStream("gzip"));
const restored = await new Response(decoded).arrayBuffer();
console.log("gzip", new Uint8Array(restored).join(","));
