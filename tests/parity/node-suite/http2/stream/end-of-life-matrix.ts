import http2 from "node:http2";

// How a server stream ends: every way to end it, at every moment of its life,
// with and without a request body. Each line is the order of the events, with
// `closed destroyed aborted rstCode` where they can change.
type End = (stream: any, log: (line: string) => void) => void;
const ends: Record<string, End> = {
  "close(0)": (stream) => stream.close(0),
  "close(2)": (stream) => stream.close(2),
  "close(2, cb)": (stream, log) => stream.close(2, () => log("callback")),
  "destroy()": (stream) => stream.destroy(),
  "destroy(error)": (stream) => stream.destroy(new Error("bad")),
};
const moments = [
  "before respond",
  "after respond",
  "after write",
  "with end",
  "in end callback",
  "in finish",
  "in close",
  "later",
];

const flags = (stream: any) =>
  [stream.closed, stream.destroyed, stream.aborted].map(Number).join("") + "/" + stream.rstCode;

const server = http2.createServer();
let current: { end: string; moment: string; done: (line: string) => void };
process.on("uncaughtException", (error: any) => console.log("uncaught", error.code, error.message));

server.on("stream", (stream: any) => {
  const { end, moment, done } = current;
  const lines: string[] = [];
  const log = (line: string) => lines.push(line);
  const act = () => {
    ends[end](stream, log);
    log("called " + flags(stream));
    process.nextTick(() => log("tick " + flags(stream)));
  };
  stream.on("error", (error: any) => log("error " + (error.code ?? error.message)));
  stream.on("aborted", () => log("aborted " + flags(stream)));
  stream.on("finish", () => {
    log("finish");
    if (moment === "in finish") act();
  });
  let closes = 0;
  stream.on("close", () => {
    log("close " + flags(stream));
    if (moment === "in close" && closes++ === 0) act();
    setTimeout(() => done(lines.join(", ")), 10);
  });

  if (moment === "before respond") return act();
  stream.respond({ ":status": 200 });
  if (moment === "after respond") return act();
  if (moment === "after write") {
    stream.write("part");
    return act();
  }
  if (moment === "later") {
    stream.write("part");
    setTimeout(act, 20);
    return;
  }
  stream.end("answer", () => {
    log("end callback");
    if (moment === "in end callback") act();
  });
  if (moment === "with end") act();
});

server.listen(0, "127.0.0.1", async () => {
  const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
  for (const method of ["GET", "POST"]) {
    for (const moment of moments) {
      for (const end of Object.keys(ends)) {
        const line = await new Promise<string>((done) => {
          current = { end, moment, done };
          const request = client.request({ ":path": "/", ":method": method });
          request.on("error", () => {});
          request.resume();
          request.end(method === "POST" ? "body" : undefined);
        });
        console.log(`${method} ${moment}: ${end}: ${line}`);
      }
    }
  }
  client.destroy();
  server.close();
  process.exit(0);
});
