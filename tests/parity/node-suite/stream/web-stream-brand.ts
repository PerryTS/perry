const fake = Object.create(ReadableStream.prototype);
console.log(fake instanceof ReadableStream);
try {
  fake.pipeThrough(new TransformStream());
  console.log("accepted source");
} catch (e) {
  console.log("source", e instanceof TypeError);
}
const source = new ReadableStream();
try {
  source.pipeThrough({ readable: fake, writable: new WritableStream() });
  console.log("accepted output");
} catch (e) {
  console.log("output", e instanceof TypeError);
}
console.log("locked", source.locked);
