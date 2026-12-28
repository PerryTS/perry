// `'connect'` carries the session and its socket, and a server session has a
// `'stream'` event of its own.
import * as http2 from "node:http2";
import { once } from "node:events";

for (const handled of [true, false]) {
  const server = http2.createServer();
  if (handled) server.on("stream", () => console.log("server stream"));
  await once(server.listen(0, "127.0.0.1"), "listening");
  const announced = once(server, "session");
  const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  const [connected, socket] = await once(client, "connect");
  console.log(connected === client, typeof socket);
  const [session] = await announced;
  const opened = once(session, "stream");
  const request = client.request({ ":path": "/a" });
  request.setEncoding("utf8");
  request.on("data", (data) => console.log("got", data));
  const [stream, headers, flags, raw] = await opened;
  console.log(headers[":path"], flags, Array.isArray(raw), stream.session === session);
  stream.respond();
  stream.end("x");
  await once(request, "close");
  client.close();
  server.close();
}
