import http2 from "node:http2";
import net from "node:net";

// A client that keeps opening and resetting streams, or that ignores the
// flow-control window, loses its connection; one that cancels some requests
// does not. Raw frames, because node's own client does neither.
const frame = (type: number, flags: number, stream: number, payload = Buffer.alloc(0)) => {
  const head = Buffer.alloc(9);
  head.writeUIntBE(payload.length, 0, 3);
  head[3] = type;
  head[4] = flags;
  head.writeUInt32BE(stream, 5);
  return Buffer.concat([head, payload]);
};
const field = (name: string, value: string) =>
  Buffer.concat([Buffer.from([0, name.length]), Buffer.from(name), Buffer.from([value.length]), Buffer.from(value)]);
const head = Buffer.concat([
  field(":method", "POST"),
  field(":scheme", "http"),
  field(":path", "/"),
  field(":authority", "x"),
]);
const CANCEL = Buffer.from([0, 0, 0, 8]);
const wait = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));

async function run(name: string, options: any, abuse: (socket: net.Socket) => Promise<number>) {
  let handled = 0;
  const server = http2.createServer(options, (request, response) => {
    handled++;
    request.on("error", () => {});
    if (request.headers["x-last"]) response.end("answer");
  });
  server.on("sessionError", () => {});
  await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
  const socket = net.connect((server.address() as any).port, "127.0.0.1");
  const goaway = new Set<number>();
  let answer = "";
  let open = true;
  let input = Buffer.alloc(0);
  socket.on("data", (data: Buffer) => {
    input = Buffer.concat([input, data]);
    while (input.length >= 9 && input.length >= 9 + input.readUIntBE(0, 3)) {
      const end = 9 + input.readUIntBE(0, 3);
      if (input[3] === 0) answer += input.toString("latin1", 9, end);
      if (input[3] === 7) goaway.add(input.readUInt32BE(13));
      input = input.subarray(end);
    }
  });
  socket.on("error", () => {});
  socket.on("close", () => (open = false));
  socket.write(Buffer.concat([Buffer.from("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n"), frame(4, 0, 0), frame(4, 1, 0)]));
  const stream = await abuse(socket);
  if (!socket.destroyed) {
    socket.write(frame(1, 5, stream, Buffer.concat([head, field("x-last", "1")])));
  }
  for (let i = 0; i < 100 && open && !answer; i++) await wait(20);
  console.log(name, "goaway", [...goaway].join(), "open", open, "answer", answer, "handled", handled > 0);
  socket.destroy();
  await new Promise<void>((closed) => server.close(() => closed()));
}

const reset = (times: number) => async (socket: net.Socket) => {
  const frames: Buffer[] = [];
  let stream = 1;
  for (let i = 0; i < times; i++, stream += 2) frames.push(frame(1, 4, stream, head), frame(3, 0, stream, CANCEL));
  socket.write(Buffer.concat(frames));
  await wait(100);
  return stream;
};

await run("some resets", {}, reset(900));
await run("many resets", {}, reset(1100));
await run("own limit", { streamResetBurst: 5, streamResetRate: 1 }, reset(20));
await run("half a limit", { streamResetBurst: 5 }, reset(20));
await run("higher limit", { streamResetBurst: 3000, streamResetRate: 1 }, reset(2000));
await run("no window", {}, async (socket) => {
  socket.write(frame(1, 4, 1, head));
  // Little enough that the server reads all of it: a close with bytes left to
  // read is a reset, which can overtake the GOAWAY.
  const data = frame(0, 0, 1, Buffer.alloc(16384));
  socket.write(Buffer.concat(Array(8).fill(data)));
  await wait(100);
  return 3;
});
