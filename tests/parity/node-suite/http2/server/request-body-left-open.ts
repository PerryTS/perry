import http2 from "node:http2";

// What a server does with a request whose body is still on its way: one that
// nobody reads holds its client back and no other stream, an answer closes it,
// and a reset reaches the program behind the data.
const wait = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));
let lines: string[] = [];
const watch = (name: string, emitter: any, events: string[]) => {
  for (const event of events) {
    emitter.on(event, (error: any) => lines.push(`${name} ${event}${error?.code ? " " + error.code : ""}`));
  }
};
type Handler = (reader: any, writer: any) => void;
let handler: Handler;
let answered = false;

const compat = http2.createServer((request, response) => {
  watch("request", request, ["aborted", "end", "close"]);
  watch("response", response, ["finish", "close"]);
  handler(request, response);
});
const streams = http2.createServer().on("stream", (stream) => {
  watch("stream", stream, ["aborted", "end", "error", "finish", "close"]);
  handler(stream, stream);
});

const count: Handler = (reader, writer) => {
  let length = 0;
  reader.on("data", (chunk: Buffer) => (length += chunk.length));
  reader.on("end", () => {
    lines.push("read " + length);
    if (!answered) writer.end("" + length);
  });
};

for (const [name, server] of [["compat", compat], ["stream", streams]] as const) {
  await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
  const url = `http://127.0.0.1:${(server.address() as any).port}`;
  let client = http2.connect(url);
  const post = (headers = {}) => {
    const stream = client.request({ ":method": "POST", ...headers });
    stream.on("error", () => {});
    return stream;
  };
  const report = (title: string) => {
    console.log(name, title, lines);
    lines = [];
  };

  handler = () => {};
  const unread = post();
  let sent = 0;
  const fill = () => {
    while (sent < 64 * 1024 * 1024) {
      sent += 16384;
      if (!unread.write(Buffer.alloc(16384))) return void unread.once("drain", fill);
    }
  };
  fill();
  await wait(100);
  handler = count;
  const sibling = post();
  let answer = "";
  sibling.on("data", (chunk) => (answer += chunk));
  sibling.end(Buffer.alloc(3_000_000));
  await new Promise((ended) => sibling.on("end", ended));
  console.log(name, "held", sent < 1024 * 1024, "sibling", answer);
  lines = [];
  unread.close(http2.constants.NGHTTP2_CANCEL);
  await wait(50);
  report("unread");

  handler = (_reader, writer) => writer.end("early");
  const early = post();
  early.resume();
  early.write(Buffer.alloc(300_000));
  await new Promise((closed) => early.on("close", closed));
  await wait(20);
  report("answered " + early.rstCode);

  answered = true;
  handler = (reader, writer) => {
    count(reader, writer);
    writer.end("early");
  };
  const reading = post();
  reading.resume();
  reading.write(Buffer.alloc(100_000));
  await wait(50);
  reading.end(Buffer.alloc(100_000));
  await wait(50);
  report("answered and read");

  answered = false;
  handler = (reader) => reader.resume();
  for (const code of [0, 2, 8]) {
    const cut = post();
    cut.write(Buffer.alloc(100_000));
    await wait(50);
    cut.close(code);
    await wait(50);
    report("reset " + code);
  }

  handler = count;
  const last = post();
  last.resume();
  last.write(Buffer.alloc(100_000));
  await wait(50);
  const closed = new Promise<void>((done) => server.close(() => done()));
  client.close();
  last.end(Buffer.alloc(100_000));
  await closed;
  lines = lines.filter((line) => line.startsWith("read"));
  report("closing");
}
