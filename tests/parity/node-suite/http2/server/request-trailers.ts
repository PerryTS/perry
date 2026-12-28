import http2 from "node:http2";
import {
  FLAG_END_HEADERS,
  FLAG_END_STREAM,
  FRAME_DATA,
  FRAME_HEADERS,
  RawClientPeer,
  frame,
  headerBlock,
  requestFrame,
  settingsPayload,
  sleep,
} from "../../../../fixtures/programs/_helpers/h2_wire.ts";

// The trailers of a request reach the stream as an event behind the body, and
// the compat request as properties; in the same read as the head or later.
const both = FLAG_END_HEADERS | FLAG_END_STREAM;
const trailers = (id: number) =>
  frame(FRAME_HEADERS, both, id, headerBlock([["x-sum", "42"], ["x-two", "a"], ["x-two", "b"]]));
const data = (id: number) => frame(FRAME_DATA, 0, id, Buffer.from("body"));

for (const api of ["request", "stream"]) {
  const server = http2.createServer();
  const watch = (reader: any) => {
    reader.on("data", (chunk: any) => console.log(api, "data", String(chunk)));
    reader.on("trailers", (block: any, flags: number) => {
      console.log(api, "trailers", block["x-sum"], block["x-two"], flags);
    });
    reader.on("end", () => {
      if (api === "stream") return console.log(api, "end");
      console.log(api, "end", JSON.stringify([reader.trailers, reader.rawTrailers]));
    });
  };
  server.on(api as any, watch as any);
  await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
  const peer = await RawClientPeer.connect((server.address() as any).port, settingsPayload([]));
  const head = (id: number) => requestFrame(id, "/", "POST", false);
  peer.send(Buffer.concat([head(1), data(1), trailers(1)]));
  await sleep(60);
  peer.send(Buffer.concat([head(3), data(3)]));
  await sleep(60);
  peer.send(trailers(3));
  await sleep(60);
  peer.socket.destroy();
  server.close();
}
