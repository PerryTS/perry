// An own accessor `_read` is the method that a read calls, over `options.read`.
import { Duplex, Readable } from "node:stream";

async function run(name: string, stream: any, get: () => any) {
  Object.defineProperty(stream, "_read", { configurable: true, get });
  let text = "";
  for await (const chunk of stream) text += chunk;
  console.log(name, text);
}
const give = (text: string) => function (this: Readable) { this.push(text); this.push(null); };
await run("over the option", new Readable({ read: give("option") }), () => give("accessor"));
await run("without an option", new Readable(), () => give("accessor"));
await run("duplex", new Duplex({ read: give("option"), write() {}, allowHalfOpen: false }), () => give("accessor"));
