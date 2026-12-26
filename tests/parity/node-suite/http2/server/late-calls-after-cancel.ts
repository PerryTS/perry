// A handler that calls the response of a cancelled request late reaches no
// other request.
import http2 from "node:http2";

const late: Array<() => void> = [];
let arrived = 0;
let cancelled = 0;
const server = http2.createServer((request: any, response: any) => {
  if (request.url === "/ok") {
    setTimeout(() => response.end("own " + request.headers["x-n"]), 2);
    return;
  }
  arrived++;
  request.on("aborted", () => cancelled++);
  request.on("error", () => {});
  response.on("error", () => {});
  if (request.url !== "/held") return;
  const end = response.end;
  const write = response.write.bind(response);
  const stream = response.stream;
  const map = new Map([[response, 1]]);
  late.push([
    () => { response.setHeader("x-late", "1"); response.end("LATE"); },
    () => write("LATE"),
    () => end.call(response, "LATE"),
    () => { stream.respond({ ":status": 500, "x-late": "1" }); stream.end("LATE"); },
    () => { for (const key of map.keys()) key.end("LATE"); },
    () => { request.setTimeout(1, () => console.log("timer of another request")); request.stream?.close?.(); },
    () => { request.stream?.end?.("LATE"); request.destroy(); },
    () => { response.setTimeout(1, () => console.log("timer of another response")); response.destroy(); },
  ][late.length]);
});
server.listen(0, "127.0.0.1", async () => {
  const origin = "http://127.0.0.1:" + (server.address() as any).port;
  const cancel = async (path: string, sessions: number, count: number) => {
    const wanted = arrived + sessions * count;
    const streams: http2.ClientHttp2Stream[] = [];
    const closed = Array.from({ length: sessions }, () => new Promise<void>((done) => {
      const session = http2.connect(origin);
      let left = count;
      for (let index = 0; index < count; index++) {
        const stream = session.request({ ":path": path });
        stream.on("error", () => {});
        stream.on("close", () => { if (--left === 0) session.close(done); });
        streams.push(stream);
      }
    }));
    while (arrived < wanted) await new Promise((done) => setImmediate(done));
    for (const stream of streams) stream.close(http2.constants.NGHTTP2_CANCEL);
    await Promise.all(closed);
  };
  await cancel("/held", 1, 8);
  for (let round = 0; round < 10; round++) await cancel("/cancel", 5, 50);
  while (cancelled < 2508) await new Promise((done) => setTimeout(done, 5));
  console.log("cancelled", cancelled);

  const session = http2.connect(origin);
  const wrong: string[] = [];
  const ask = (n: string) => new Promise<void>((done) => {
    const stream = session.request({ ":path": "/ok", "x-n": n });
    let body = "";
    let head: any;
    stream.on("response", (headers) => head = headers);
    stream.on("data", (chunk) => body += chunk);
    stream.on("error", (error: any) => wrong.push(n + error.code));
    stream.on("close", () => {
      if (body !== "own " + n || head[":status"] !== 200 || head["x-late"]) wrong.push(n + body);
      done();
    });
  });
  for (const [index, call] of late.entries()) {
    const answers = Array.from({ length: 50 }, (_, n) => ask(index + "-" + n));
    setTimeout(() => {
      try {
        call();
      } catch (error: any) {
        console.log(index, error.code);
      }
    }, 1);
    await Promise.all(answers);
  }
  console.log("late calls", late.length, "wrong answers", wrong);
  session.close();
  server.close();
});
