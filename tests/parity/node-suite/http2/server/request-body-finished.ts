import http2 from "node:http2";
import { finished, pipeline, Writable } from "node:stream";

// `finished()`, `pipeline()` and the state flags of a request whose body is on
// its way, complete, or cut.
const wait = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));
const flags = (reader: any) => `readable ${reader.readable} ended ${reader.readableEnded}`;
const code = (error: any) => error?.code ?? "ok";
type Handler = (reader: any, writer: any, log: (line: string) => void) => void;
let handler: (reader: any, writer: any) => void;

const compat = http2.createServer((request, response) => handler(request, response));
const streams = http2.createServer().on("stream", (stream) => {
  stream.on("error", () => {});
  handler(stream, stream);
});

const whole = async (stream: any) => {
  stream.write(Buffer.alloc(40_000));
  await wait(40);
  stream.end(Buffer.alloc(40_000));
};
const cut = async (stream: any) => {
  stream.write(Buffer.alloc(40_000));
  await wait(40);
  stream.destroy();
};
const slow = () => new Writable({ write: (_chunk, _encoding, done) => void setTimeout(done, 1) });

for (const [name, server] of [["compat", compat], ["stream", streams]] as const) {
  await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
  const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  const check = async (title: string, send: (stream: any) => Promise<void>, run: Handler) => {
    const lines: string[] = [];
    handler = (reader, writer) => run(reader, writer, (line) => lines.push(line));
    const stream = client.request({ ":method": "POST" });
    stream.on("error", () => {});
    stream.resume();
    const closed = new Promise((done) => stream.on("close", done));
    await send(stream);
    await closed;
    await wait(20);
    console.log(name, title, lines);
  };

  await check("flags", whole, (reader, writer, log) => {
    log(flags(reader));
    reader.once("data", () => log("data " + flags(reader)));
    reader.on("end", () => {
      log("end " + flags(reader));
      writer.end("ok");
    });
  });
  await check("held", async (stream) => void stream.end("body"), async (reader, writer, log) => {
    reader.pause();
    await wait(40);
    log(flags(reader));
    reader.on("end", () => writer.end("ok"));
    reader.resume();
  });
  await check("read late", whole, async (reader, writer, log) => {
    reader.resume();
    reader.on("end", () => writer.end("ok"));
    await new Promise((done) => reader.on("close", done));
    finished(reader, (error) => log("finished " + code(error)));
  });
  await check("target fails", whole, (reader, writer, log) => {
    const full = new Writable({ write: (_chunk, _encoding, done) => done(new Error("full")) });
    pipeline(reader, full, (error) => {
      log(`${error?.message} ${flags(reader)}`);
      if (!writer.destroyed) writer.end("ok");
    });
  });
  await check("without a body", async (stream) => void stream.end(), async (reader, writer, log) => {
    log(flags(reader));
    finished(reader, (error) => log("finished " + code(error)));
    await wait(20);
    writer.end("ok");
  });
  for (const [how, send] of [["whole", whole], ["cut", cut]] as const) {
    await check("finished " + how, send, (reader, writer, log) => {
      finished(reader, { writable: false }, (error) => {
        log(code(error));
        if (!error) writer.end("ok");
      });
      reader.resume();
    });
    await check("pipeline " + how, send, (reader, writer, log) => {
      const target = slow();
      pipeline(reader, target, (error) => {
        log(`${code(error)} ${target.destroyed}`);
        if (!error) writer.end("ok");
      });
    });
    await check("answered first " + how, send, (reader, writer, log) => {
      pipeline(reader, slow(), (error) => log(code(error)));
      writer.end("early");
    });
  }
  // A reset that comes with the head and the body is no end either.
  let ends = 0;
  handler = (reader) => {
    pipeline(reader, slow(), (error) => void (error || ends++));
  };
  for (let i = 0; i < 40; i++) {
    const stream = client.request({ ":method": "POST" });
    stream.on("error", () => {});
    stream.write(Buffer.alloc(30_000));
    setTimeout(() => stream.destroy(), i % 7);
  }
  await wait(100);
  console.log(name, "reset at once", ends);
  client.destroy();
  server.close();
}
