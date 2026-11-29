async function collect(stream: ReadableStream<string>) {
  const chunks: string[] = [];
  for await (const chunk of stream) chunks.push(chunk);
  return chunks.join("");
}

const response = new Response("héllo, wörld");
const stream = response.textStream();
console.log(stream instanceof ReadableStream, response.bodyUsed);
console.log(JSON.stringify(await collect(stream)));
console.log(response.bodyUsed);

try {
  response.textStream();
} catch (e: any) {
  console.log("again", e.name, e.message);
}

const read = new Response("x");
await read.text();
try {
  read.textStream();
} catch (e: any) {
  console.log("after text()", e.name, e.message);
}

const empty = await new Response(null).textStream().getReader().read();
console.log("null body", empty.done, empty.value);

const bytes = new TextEncoder().encode("€uro");
const split = new Response(
  new ReadableStream({
    start(controller) {
      controller.enqueue(bytes.slice(0, 1));
      controller.enqueue(bytes.slice(1));
      controller.close();
    },
  }),
);
console.log("split multibyte", JSON.stringify(await collect(split.textStream())));

const dynamic: any = new Response("dynamic");
const key = ["text", "Stream"].join("");
console.log(typeof dynamic[key], JSON.stringify(await collect(dynamic[key]())));

const reflective = Response.prototype.textStream.call(new Response("reflective"));
console.log("reflective", JSON.stringify(await collect(reflective)));
