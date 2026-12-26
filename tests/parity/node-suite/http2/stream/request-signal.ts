// The `signal` of `session.request()` closes the stream with CANCEL, and the
// session goes on.
import * as http2 from "node:http2";
import { addAbortSignal } from "node:stream";
import { once } from "node:events";

const server = http2.createServer();
server.on("stream", (stream, headers) => {
  stream.on("error", () => {});
  stream.respond();
  if (headers[":path"] === "/end") stream.end("hello");
});
await once(server.listen(0, "127.0.0.1"), "listening");
const session = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);

const outcome = async (name: string, stream: any) => {
  const errors: string[] = [];
  stream.on("error", (error: any) => errors.push(`${error.name} ${error.code} ${error.cause}`));
  stream.resume();
  await new Promise((resolve) => stream.on("close", resolve));
  console.log(name, errors.join(), stream.rstCode, stream.destroyed);
};
await outcome("aborted before", session.request({}, { signal: AbortSignal.abort("early") }));
{
  const controller = new AbortController();
  const stream = session.request({}, { signal: controller.signal });
  controller.abort("at once");
  await outcome("aborted at once", stream);
}
{
  const controller = new AbortController();
  const stream = session.request({}, { signal: controller.signal });
  stream.on("response", () => controller.abort("answered"));
  await outcome("aborted later", stream);
}
{
  const controller = new AbortController();
  const stream = addAbortSignal(controller.signal, session.request({}));
  stream.on("response", () => controller.abort("added"));
  await outcome("addAbortSignal", stream);
}
const last = session.request({ ":path": "/end" }, { signal: new AbortController().signal });
last.setEncoding("utf8");
let text = "";
last.on("data", (chunk) => { text += chunk; });
await outcome("next", last);
console.log(text);
session.close();
server.close();
