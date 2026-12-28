// compose() takes a WHATWG TransformStream in any place, as node's does.
import { compose, PassThrough, Readable } from "node:stream";

const upper = () =>
  new TransformStream({
    transform(chunk, controller) {
      controller.enqueue(String(chunk).toUpperCase());
    },
  });

async function read(name: string, composed: any) {
  console.log(name, (await composed.toArray()).map(String).join());
}

await read("method", (Readable.from(["a", "b"]) as any).compose(upper()));

const web = new ReadableStream({
  start(controller) {
    controller.enqueue("c");
    controller.enqueue("d");
    controller.close();
  },
});
await read("web source", (compose as any)(web, upper()));

const first = (compose as any)(upper(), new PassThrough({ objectMode: true }));
first.write("e");
first.end("f");
await read("first", first);

const middle = (compose as any)(
  new PassThrough({ objectMode: true }),
  upper(),
  async function* (source: any) {
    let count = 0;
    for await (const chunk of source) yield `${chunk}${++count}`;
  },
);
middle.write("g");
middle.end("h");
await read("middle", middle);
