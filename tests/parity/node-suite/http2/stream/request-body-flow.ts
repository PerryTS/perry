import http2 from "node:http2";
import { PassThrough } from "node:stream";

// Adding a `'data'` listener only starts the flow: `pause()`, `resume()`, other
// listeners, `setEncoding()` and `removeListener()` of the same turn count
// before the first chunk. The compat request and the stream follow one rule.
type Log = (...args: unknown[]) => void;
const cases: Record<string, (body: any, log: Log, done: () => void) => void> = {
  "/order": (body, log, done) => {
    let inside = true;
    body.on("data", () => {
      log("data inside on()", inside);
      Promise.resolve().then(() => log("microtask"));
      process.nextTick(() => log("tick"));
    });
    inside = false;
    body.on("end", () => (log("end"), done()));
    process.nextTick(() => log("tick of the listener"));
  },
  "/two": (body, log, done) => {
    body.on("end", () => (log("end"), done()));
    body.on("data", (chunk: any) => log("first", String(chunk)));
    body.on("data", (chunk: any) => log("second", String(chunk)));
    body.once("data", (chunk: any) => log("once", String(chunk)));
  },
  "/pause": (body, log, done) => {
    body.on("data", (chunk: any) => log("data", String(chunk)));
    body.on("end", () => (log("end"), done()));
    body.pause();
    setTimeout(() => {
      log("resume");
      body.resume();
    }, 20);
  },
  "/pause-resume": (body, log, done) => {
    body.on("data", (chunk: any) => log("data", String(chunk)));
    body.pause();
    body.resume();
    body.on("end", () => (log("end"), done()));
    log("listening");
  },
  "/encoding": (body, log, done) => {
    body.on("data", (chunk: any) => log(typeof chunk, chunk));
    body.setEncoding("hex");
    body.on("end", () => (log("end"), done()));
  },
  "/remove": (body, log, done) => {
    const removed = () => log("removed listener ran");
    body.on("data", removed).once("data", removed).on("end", removed);
    body.removeListener("data", removed).off("data", removed).off("end", removed);
    body.on("end", () => (log("end"), done()));
  },
  // Without its `'readable'` listener the body flows to the `'data'` one.
  "/remove-readable": (body, log, done) => {
    const removed = () => log("removed listener ran");
    body.on("readable", removed);
    body.on("data", (chunk: any) => log("data", String(chunk)));
    body.removeListener("readable", removed);
    body.on("end", () => (log("end"), done()));
  },
  "/remove-readable-first": (body, log, done) => {
    const removed = () => log("removed listener ran");
    body.on("readable", removed).off("readable", removed);
    body.on("data", (chunk: any) => log("data", String(chunk)));
    body.on("end", () => (log("end"), done()));
  },
  "/once-readable": (body, log, done) => {
    body.once("readable", () => log("readable"));
    body.on("data", (chunk: any) => log("data", String(chunk)));
    body.on("end", () => (log("end"), done()));
  },
  "/later": (body, log, done) => {
    setTimeout(() => {
      body.on("data", (chunk: any) => log("data", String(chunk)));
      body.on("data", (chunk: any) => log("second", String(chunk)));
      body.on("end", () => (log("end"), done()));
      log("listening");
    }, 10);
  },
  "/readable": (body, log, done) => {
    body.on("readable", () => {
      for (let chunk; (chunk = body.read()) !== null; ) log("read", String(chunk));
    });
    body.on("data", (chunk: any) => log("data", String(chunk)));
    body.on("end", () => (log("end"), done()));
    log("read in the same turn", body.read());
  },
  "/iterate": async (body, log, done) => {
    body.setEncoding("utf8");
    for await (const chunk of body) log("chunk", chunk);
    done();
  },
  "/pipe": (body, log, done) => {
    const through = new PassThrough();
    body.once("data", (chunk: any) => log("data", String(chunk)));
    body.pipe(through);
    through.on("data", (chunk: any) => log("piped", String(chunk)));
    through.on("end", () => (log("piped end"), done()));
  },
  "/throw": (body, log, done) => {
    body.on("data", () => {
      throw new Error("in data");
    });
    body.on("data", () => log("listener after the throw"));
    body.on("end", () => (log("end"), done()));
  },
  "/answered": (body, log, done) => {
    body.on("data", (chunk: any) => log("data", String(chunk)));
    body.on("end", () => log("end"));
    done();
  },
};
process.on("uncaughtException", (error) => console.log("uncaught", error.message));

const serve = async (kind: string, server: any) => {
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const client = http2.connect("http://127.0.0.1:" + server.address().port);
  for (const path of Object.keys(cases)) {
    // An empty stream has ended before a late listener comes.
    for (const body of kind === "stream" && /later|pause$/.test(path) ? ["body"] : ["body", ""]) {
      const answer = await new Promise((resolve) => {
        const request = client.request({ ":path": path, ":method": "POST" });
        let text = "";
        request.on("data", (chunk) => (text += chunk));
        request.on("close", () => resolve(text));
        body ? request.end(body) : request.end();
      });
      console.log(kind, path, JSON.stringify(body), answer);
    }
  }
  client.close();
  server.close();
};
const log: Log = (...args) => console.log(" ", ...args);
await serve("compat", http2.createServer((request, response) => {
  cases[request.url](request, log, () => response.end("ok"));
}));
await serve("stream", http2.createServer().on("stream", (stream: any, headers: any) => {
  cases[headers[":path"]](stream, log, () => {
    stream.respond();
    stream.end("ok");
  });
}));
