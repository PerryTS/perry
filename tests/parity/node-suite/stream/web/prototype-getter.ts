// A getter a program adds to a web stream prototype gives a callable method.
let controller: any;
let transformController: any;
const writable = new WritableStream({ start(c) { controller = c; } });
const transform = new TransformStream({ start(c) { transformController = c; } });
const objects: [string, any][] = [
  ["WritableStream", writable],
  ["WritableStreamDefaultController", controller],
  ["WritableStreamDefaultWriter", writable.getWriter()],
  ["TransformStream", transform],
  ["TransformStreamDefaultController", transformController],
  ["ReadableStream", new ReadableStream()],
  ["ReadableStreamDefaultReader", new ReadableStream().getReader()],
];

for (const [name, object] of objects) {
  const log: string[] = [];
  const prototype = Object.getPrototypeOf(object);
  Object.defineProperty(prototype, "added", {
    configurable: true,
    get() {
      log.push("get");
      return () => {
        log.push("call");
        return "ok";
      };
    },
  });
  console.log(name, object.added(log.push("argument")), log.join());
}
