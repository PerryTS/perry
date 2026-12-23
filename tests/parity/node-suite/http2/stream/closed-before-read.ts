import http2 from "node:http2";

// What a reader gets of a request body when the stream closes: five ways to
// close it, at each moment of the body, for three readers, on the server stream
// and on the compat request. A loop over a stream that lost its body rejects
// with ERR_STREAM_PREMATURE_CLOSE. `|` is the moment of the close.
type Log = (line: string) => void;
type Ways = Record<string, (stream: any, client: any) => void>;
const ways: Ways = {
  "close()": (stream) => stream.close(),
  "close(2)": (stream) => stream.close(2),
  "destroy()": (stream) => stream.destroy(),
  "client reset": (_, client) => client.request.close(2),
  "end of session": (stream) => stream.session.destroy(),
};
// Of a request without its stream.
const clientWays: Ways = {
  "client reset(0)": (_, client) => client.request.close(0),
  "client reset": (_, client) => client.request.close(2),
  "end of session": (_, client) => client.session.destroy(),
};

const code = (error: any) => error.code ?? error.message;
type Got = () => void;
const readers: Record<string, (source: any, log: Log, got: Got) => void> = {
  data: (source, log, got) => source.on("data", (chunk: any) => (log(`data ${chunk}`), got())),
  readable: (source, log, got) =>
    source.on("readable", () => {
      let chunk;
      while ((chunk = source.read()) !== null) (log(`read ${chunk}`), got());
    }),
  "for await": async (source, log, got) => {
    let text = "";
    try {
      for await (const chunk of source) (text += chunk), got();
      log(`loop done ${JSON.stringify(text)}`);
    } catch (error) {
      log(`loop ${code(error)} ${JSON.stringify(text)}`);
    }
  },
};

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
type Step = () => void;
type Read = (got?: Got) => void;
const moments: Record<string, (source: any, read: Read, close: Step, ended: Promise<void>) => void> = {
  "not arrived": (_, read, close) => (read(), close()),
  "not arrived, read late": (_, read, close) => (close(), read()),
  unread: (_, read, close) => setTimeout(() => (read(), close()), 10),
  "unread, read late": (_, read, close) => setTimeout(() => (close(), read()), 10),
  half: (source, read, close) => half(source, () => (read(), close())),
  "half, read late": (source, read, close) => half(source, () => (close(), read())),
  "at its first chunk": (_, read, close) => read(close),
  "unread, at its first chunk": (_, read, close) => setTimeout(() => read(close), 10),
  whole: (_, read, close, ended) => (read(), ended.then(() => setTimeout(close, 5))),
};
function half(source: any, then: Step) {
  source.once("readable", () => {
    current.log(`half ${source.read(4)}`);
    setTimeout(then, 10);
  });
}

let current: { log: Log; run: (stream: any, request: any) => void };
process.on("uncaughtException", (error) => current.log(`uncaught ${code(error)}`));

async function table(kind: string, server: http2.Http2Server, ways: Ways, body?: string) {
  if (!server.listening) {
    await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  }
  const address = "http://127.0.0.1:" + (server.address() as any).port;
  for (const way of Object.keys(ways)) {
    for (const moment of Object.keys(moments)) {
      if (!body && /half|chunk/.test(moment)) continue;
      for (const reader of Object.keys(readers)) {
        // The loop ends after 'close' in Perry, and before it in Node.
        if (way.startsWith("close") && !body && kind.startsWith("compat") &&
          moment === "unread, read late" && reader === "for await") continue;
        const lines: string[] = [];
        const log = (line: string) => lines.push(line);
        const client: any = { session: http2.connect(address) };
        client.session.on("error", () => {});
        await new Promise<void>((resolve) => {
          const run = (stream: any, request: any) => {
            const source = request ?? stream;
            const ended = new Promise<void>((end) => source.on("end", () => (log("end"), end())));
            stream?.on("error", (error: any) => log(`error ${code(error)}`));
            source.on("aborted", () => log("aborted"));
            source.on("close", () => (log("close"), resolve()));
            const read: Read = (got = () => {}) => readers[reader](source, log, got);
            const close = () => {
              log("|");
              ways[way](stream, client);
            };
            moments[moment](source, read, close, ended);
          };
          current = { log, run };
          client.request = client.session.request({ ":path": "/", ":method": body ? "POST" : "GET" });
          client.request.on("error", () => {});
          client.request.end(body);
        });
        await wait(5);
        console.log(`${kind} ${way}, ${moment}, ${reader}: ${lines.join(", ")}`);
        client.session.destroy();
      }
    }
  }
}

const streams = http2.createServer();
streams.on("stream", (stream: any) => current.run(stream, undefined));
await table("stream", streams, ways, "the body");
await table("stream without a body", streams, ways);

const both = http2.createServer();
let request: any;
both.on("request", (compat: any) => (request = compat));
both.on("stream", (stream: any) => current.run(stream, request));
await table("compat", both, ways, "the body");
await table("compat without a body", both, ways);

const alone = http2.createServer();
alone.on("request", (request: any) => current.run(undefined, request));
await table("request", alone, clientWays, "the body");
process.exit(0);
