// What a client hears when its stream ends before the response does.
import * as http2 from "node:http2";

const { NGHTTP2_INTERNAL_ERROR, NGHTTP2_CANCEL, NGHTTP2_REFUSED_STREAM } = http2.constants;
const server = http2.createServer();
server.on("stream", (stream, headers) => {
  stream.on("error", () => {});
  stream.on("aborted", () => console.log("server aborted", headers[":path"]));
  if (headers[":path"] === "/refused") return stream.close(NGHTTP2_REFUSED_STREAM);
  stream.respond({ ":status": 200 });
  stream.write("x");
  const after = (act: () => void) => setTimeout(act, 20);
  if (headers[":path"] === "/internal") after(() => stream.close(NGHTTP2_INTERNAL_ERROR));
  if (headers[":path"] === "/cancel") after(() => stream.close(NGHTTP2_CANCEL));
  if (headers[":path"] === "/none") after(() => stream.close());
  if (headers[":path"] === "/session") after(() => stream.session!.destroy());
});

server.listen(0, "127.0.0.1", async () => {
  const url = `http://127.0.0.1:${(server.address() as any).port}`;
  const client = http2.connect(url);
  const run = (path: string, act?: (req: http2.ClientHttp2Stream) => void) =>
    new Promise<void>((resolve) => {
      const events: string[] = [];
      const req = client.request({ ":path": path });
      req.on("response", (headers) => events.push(`response ${headers[":status"]}`));
      req.on("data", (chunk) => { events.push(`data ${chunk}`); act?.(req); });
      req.on("aborted", () => events.push("aborted"));
      req.on("end", () => events.push("end"));
      req.on("error", (error: any) => events.push(`error ${error.code} ${error.message}`));
      req.on("close", () => {
        // After session.destroy() Node's code is a race between the client's own
        // GOAWAY and the server's close: 0 on macOS and 8 elsewhere in this
        // program, and either one on macOS without the 20 ms delay.
        const code = path === "/session" ? "not fixed" : req.rstCode;
        console.log(path, events.join(", "), "code", code);
        setTimeout(resolve, 20);
      });
    });

  for (const path of ["/internal", "/cancel", "/none", "/refused"]) await run(path);
  await run("/client-close", (req) => req.close(NGHTTP2_CANCEL));
  await run("/client-destroy", (req) => { req.destroy(new Error("mine")); });
  await run("/client-destroy-plain", (req) => { req.destroy(); });
  await run("/session");

  client.close();
  const doomed = http2.connect(url);
  const late = doomed.request({ ":path": "/late" });
  late.on("error", (error: any) => console.log("late", error.code, error.message));
  late.on("close", () => {
    console.log("late close", late.rstCode, late.id);
    const refused = doomed.request({ ":path": "/" });
    refused.on("error", (error: any) => console.log("refused", error.code, error.message));
    refused.on("close", () => server.close(() => console.log("server close")));
  });
  doomed.destroy();
});
