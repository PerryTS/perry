// Nothing a handler puts in the head, the trailers or the early hints can start
// a line of its own.
import http from "node:http";
import net from "node:net";

const bad = "a\r\nX-Injected: 1";
const badName = "X-A: 1\r\nX-B";
const cases: Record<string, (response: any) => void> = {
  value: (r) => r.setHeader("X-A", bad),
  name: (r) => r.setHeader(badName, "1"),
  append: (r) => r.appendHeader("X-A", ["1", bad]),
  "append name": (r) => r.appendHeader(badName, "1"),
  setHeaders: (r) => r.setHeaders(new Map([["X-A", bad]])),
  "writeHead object": (r) => r.writeHead(200, { "X-A": bad }),
  "writeHead flat": (r) => r.writeHead(200, ["X-A", bad]),
  "writeHead pairs": (r) => r.writeHead(200, [["X-A", bad]]),
  "writeHead good pairs": (r) => r.writeHead(200, [["X-A", "1"], ["X-B", "2"]]),
  "writeHead odd": (r) => r.writeHead(200, ["X-A", "1", "X-B"]),
  "writeHead odd, merged": (r) => (r.setHeader("X-Z", "1"), r.writeHead(200, ["X-A"])),
  message: (r) => r.writeHead(200, bad),
  "message and headers": (r) => r.writeHead(200, bad, { "X-Z": "1" }),
  "message above U+00FF": (r) => r.writeHead(200, "\u20ac"),
  statusMessage: (r) => void (r.statusMessage = bad),
  "statusMessage, writeHead": (r) => ((r.statusMessage = bad), r.writeHead(200)),
  "statusMessage, write": (r) => ((r.statusMessage = bad), r.write("a")),
  "message corrected": (r) => {
    try {
      r.writeHead(200, bad);
    } catch (error: any) {
      console.log("  first", error.code, r.headersSent);
    }
    r.statusMessage = "Fine";
  },
  trailer: (r) => (r.setHeader("Trailer", "X-T"), r.write("a"), r.addTrailers({ "X-T": bad })),
  "trailer name": (r) => (r.setHeader("Trailer", "X-T"), r.write("a"), r.addTrailers({ [badName]: "1" })),
  "trailer pair": (r) => (r.setHeader("Trailer", "X-T"), r.write("a"), r.addTrailers([["X-T", bad]])),
  "good trailers": (r) => (r.setHeader("Trailer", "X-T"), r.write("a"), r.addTrailers([["X-T", 1]])),
  hints: (r) => r.writeEarlyHints({ link: "</a>; rel=preload\r\nX-Injected: 1" }),
  "hint value": (r) => r.writeEarlyHints({ link: "</a>; rel=preload", "x-a": bad }),
  "hint name": (r) => r.writeEarlyHints({ link: "</a>; rel=preload", [badName]: "1" }),
};
const server = http.createServer((request, response) => {
  const run = cases[decodeURIComponent(request.url!.slice(1))]!;
  let result = "ok";
  try {
    run(response);
  } catch (error: any) {
    result = `${error.name} ${error.code} ${JSON.stringify(error.message)}`;
  }
  console.log("  handler", result);
  try {
    response.end("end");
  } catch (error: any) {
    console.log("  end", error.code, error.message);
    request.socket.destroy();
  }
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const { port } = server.address() as any;
for (const name of Object.keys(cases)) {
  const answer = await new Promise<string>((done) => {
    let text = "";
    const socket = net.connect(port, "127.0.0.1", () => {
      socket.write(`GET /${encodeURIComponent(name)} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n`);
    });
    socket.on("data", (data) => (text += data));
    socket.on("error", () => {});
    socket.on("close", () => done(text));
  });
  const lines = answer.split("\r\n").filter((line) => /^(HTTP|X-|0$)/i.test(line));
  console.log(name, JSON.stringify(lines));
}
server.close();
