import http2 from "node:http2";

// How a server stream, the compat request and response, and all three together
// end: by a reset from the client, by the end of the session, and with a body
// that the program has paused. Each line is the order of the events, with
// `closed destroyed aborted rstCode` where they can change.
type Log = (line: string) => void;
const flags = (stream: any) =>
  [stream.closed, stream.destroyed, stream.aborted].map(Number).join("") + "/" + stream.rstCode;
const code = (error: any) => (error ? (error.code ?? error.message) : error);

type Case = (stream: any, log: Log, request: () => any) => void;
const answered = (stream: any) => {
  stream.respond();
  stream.write("part");
};
const streams: Record<string, Case> = {
  "client close(0)": (stream, _, request) => {
    answered(stream);
    setTimeout(() => request().close(0), 15);
  },
  "client close(2)": (stream, _, request) => {
    answered(stream);
    setTimeout(() => request().close(2), 15);
  },
  "client close(8)": (stream, _, request) => {
    answered(stream);
    setTimeout(() => request().close(8), 15);
  },
  "client close(2) before respond": (_, __, request) => {
    setTimeout(() => request().close(2), 15);
  },
  "client close(2), then late calls": (stream, log, request) => {
    answered(stream);
    setTimeout(() => request().close(2), 15);
    stream.on("close", () => {
      log("write " + stream.write("late", (error: any) => log("write callback " + code(error))));
      stream.close(4);
      stream.destroy(new Error("late"));
      log("after " + flags(stream));
    });
  },
  "session.destroy()": (stream, log) => {
    answered(stream);
    setTimeout(() => {
      stream.session.destroy();
      log("called " + flags(stream));
    }, 15);
  },
  "paused body, end": (stream, log) => {
    stream.pause();
    stream.on("end", () => log("end"));
    stream.respond();
    stream.end("answer", () => log("end callback"));
    setTimeout(() => {
      log("resume " + flags(stream));
      stream.resume();
    }, 30);
  },
  "paused body, close(0)": (stream, log) => {
    stream.pause();
    stream.on("end", () => log("end"));
    stream.close(0);
  },
  "paused body, close(2)": (stream, log) => {
    stream.pause();
    stream.on("end", () => log("end"));
    stream.close(2);
  },
  "read body, end": (stream, log) => {
    stream.on("data", () => log("data"));
    stream.on("end", () => log("end"));
    stream.respond();
    // With data Node may destroy the stream before its 'finish'.
    stream.end(() => log("end callback"));
  },
  "read body, close(0)": (stream, log) => {
    stream.on("data", () => log("data"));
    stream.on("end", () => log("end"));
    stream.close(0);
  },
  "end, destroy: callbacks": (stream, log) => {
    stream.respond();
    stream.write("a", (error: any) => log("write callback " + code(error)));
    stream.end("b", (error: any) => log("end callback " + code(error)));
    stream.destroy();
  },
  "end, destroy(error): callbacks": (stream, log) => {
    stream.respond();
    stream.write("a", (error: any) => log("write callback " + code(error)));
    stream.end("b", (error: any) => log("end callback " + code(error)));
    stream.destroy(new Error("bad"));
  },
  "close(2), then immediate": (stream, log) => {
    stream.respond();
    stream.close(2);
    setImmediate(() => log("immediate"));
  },
  "destroy(), then immediate": (stream, log) => {
    stream.destroy();
    setImmediate(() => log("immediate"));
  },
  "close(0), then end()": (stream, log) => {
    stream.close(0);
    stream.end("late", (error: any) => log("end callback " + code(error)));
  },
  "destroy(), then end()": (stream, log) => {
    stream.destroy();
    stream.end((error: any) => log("end callback " + code(error)));
  },
};

type CompatCase = (request: any, response: any, client: () => any) => void;
const pairs: Record<string, CompatCase> = {
  "end": (request, response) => {
    request.resume();
    response.end("answer");
  },
  "end without data": (request, response) => {
    request.resume();
    response.end();
  },
  "end later": (request, response) => {
    request.resume();
    setTimeout(() => response.end("answer"), 15);
  },
  "client close(8)": (request, response, client) => {
    request.resume();
    response.write("part");
    setTimeout(() => client().close(8), 15);
  },
  "client close(2) before the answer": (request, _, client) => {
    request.resume();
    setTimeout(() => client().close(2), 15);
  },
};

let current: { name: string; log: Log; request: () => any; closed: () => void };
process.on("uncaughtException", (error: any) => current.log("uncaught " + code(error)));

async function run(kind: string, server: http2.Http2Server, names: string[]) {
  await new Promise<void>((listening) => server.listen(0, "127.0.0.1", listening));
  const address = "http://127.0.0.1:" + (server.address() as any).port;
  for (const name of names) {
    const client = http2.connect(address);
    client.on("error", () => {});
    const lines: string[] = [];
    let request: any;
    const closed = new Promise<void>((resolve) => {
      current = { name, log: (line) => lines.push(line), request: () => request, closed: resolve };
    });
    request = client.request({ ":path": "/", ":method": "POST" });
    request.on("error", () => {});
    request.resume();
    request.end("body");
    await closed;
    await new Promise((next) => setTimeout(next, 20));
    console.log(`${kind} ${name}: ${lines.join(", ")}`);
    client.destroy();
  }
}

const streamServer = http2.createServer();
streamServer.on("stream", (stream: any) => {
  const { name, log, request, closed } = current;
  stream.on("error", (error: any) => log("error " + code(error)));
  stream.on("aborted", () => log("aborted " + flags(stream)));
  stream.on("finish", () => log("finish"));
  stream.on("close", () => {
    log("close " + flags(stream));
    closed();
  });
  streams[name](stream, log, request);
});

const pairListener = (request: any, response: any) => {
  const { name, log, request: client, closed } = current;
  request.on("aborted", () => log("aborted"));
  request.on("end", () => log("request end"));
  request.on("close", () => log("request close " + request.aborted));
  response.on("finish", () => log("finish"));
  response.on("close", () => {
    log("response close " + response.writableEnded);
    closed();
  });
  pairs[name](request, response, client);
};
const pairServer = http2.createServer(pairListener);
const sharedServer = http2.createServer(pairListener);
sharedServer.on("stream", (stream: any) => {
  const { log } = current;
  for (const event of ["aborted", "finish", "close"]) {
    stream.on(event, () => log("stream " + event));
  }
});

await run("stream", streamServer, Object.keys(streams));
await run("compat", pairServer, Object.keys(pairs));
await run("shared", sharedServer, Object.keys(pairs));
process.exit(0);
