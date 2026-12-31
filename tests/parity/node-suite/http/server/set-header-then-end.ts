// `setHeader(...)` and `end(body)` with no `writeHead` between them: the bytes
// of the answer, and what the response tells the program before and after it.
import * as http from "node:http";
import * as net from "node:net";

type Handler = (req: http.IncomingMessage, res: http.ServerResponse) => void;
const notes: string[] = [];
const note = (...what: unknown[]) => notes.push(what.join(" "));
const attempt = (run: () => unknown) => {
  try {
    return String(run());
  } catch (error) {
    const e = error as NodeJS.ErrnoException;
    return `${e.name} ${e.code}`;
  }
};
const get = (path = "/", more = "", method = "GET", version = "1.1") =>
  `${method} ${path} HTTP/${version}\r\nHost: x\r\n${more}\r\n`;
const same = (n: number) => Array.from({ length: n }, () => get());
const chinese = "\u4e2d\u6b63\u8def";
const state = (res: http.ServerResponse) =>
  note("  state", res.headersSent, res.writableEnded, res.statusCode, res.statusMessage);
const headers = (res: http.ServerResponse) =>
  note("  headers", JSON.stringify(res.getHeaders()), res.getHeaderNames().join());
const kept: string[] = [];

// Each case: the handler, then the requests, one after another on one connection.
const cases: Record<string, [Handler, string[]?, http.ServerOptions?]> = {
  json: [(_, res) => {
    res.setHeader("Content-Type", "application/json");
    res.end(JSON.stringify({ a: 1, chinese }));
  }],
  numbers: [(_, res) => {
    res.setHeader("X-N", 12);
    res.setHeader("X-Zero", 0);
    res.setHeader("X-Minus-Zero", -0);
    res.setHeader("X-Half", 1.5);
    res.setHeader("X-Minus", -3);
    res.setHeader("X-Big", 1e21);
    res.end("n");
  }],
  "forty names": [(_, res) => {
    for (let i = 0; i < 40; i++) res.setHeader("X-" + i, "v" + i);
    res.end("many");
  }],
  "a name again": [(_, res) => {
    res.setHeader("X-A", "1");
    res.setHeader("X-B", "b");
    res.setHeader("x-a", "2");
    headers(res);
    res.end("again");
  }],
  "empty value, tab": [(_, res) => {
    res.setHeader("X-E", "");
    res.setHeader("X-T", "a\tb ");
    res.end("e");
  }],
  lists: [(_, res) => {
    res.setHeader("Set-Cookie", ["a=1", "b=2"]);
    res.setHeader("X-L", ["p", "q"]);
    res.end("l");
  }],
  "latin1 value": [(_, res) => {
    res.setHeader("X-L", "caf\u00e9");
    res.end("l");
  }],
  refused: [(_, res) => {
    note("  name", attempt(() => res.setHeader("bad name", "x")));
    note("  no name", attempt(() => res.setHeader("", "x")));
    note("  line end", attempt(() => res.setHeader("X-V", "a\nb")));
    note("  undefined", attempt(() => res.setHeader("X-U", undefined as never)));
    note("  chinese", attempt(() => res.setHeader("X-C", chinese)));
    headers(res);
    res.setHeader("X-Ok", "1");
    res.end("r");
  }],
  "read before": [(_, res) => {
    res.setHeader("X-A", "a");
    note("  read", res.getHeader("x-a"), res.hasHeader("X-A"), res.hasHeader("x"), res.getHeader("x"));
    res.setHeader("X-B", 5);
    headers(res);
    res.end("read");
  }],
  "read after": [(_, res) => {
    res.setHeader("X-A", "a");
    res.setHeader("X-N", 7);
    state(res);
    res.end("read");
    state(res);
    headers(res);
    note("  type", typeof res.getHeader("x-n"));
  }],
  "set after the end": [(_, res) => {
    res.setHeader("X-A", "a");
    res.end("after");
    note("  set", attempt(() => res.setHeader("X-C", "1")));
    note("  remove", attempt(() => res.removeHeader("X-A")));
    note("  append", attempt(() => res.appendHeader("X-A", "b")));
    note("  writeHead", attempt(() => res.writeHead(200)));
    headers(res);
  }],
  "ended again": [(_, res) => {
    res.on("error", (error: NodeJS.ErrnoException) => note("  error", error.code));
    res.setHeader("X-A", "a");
    res.end("one", () => note("  callback one"));
    res.end("two", (error?: NodeJS.ErrnoException) => note("  callback two", error?.code));
    res.end();
    state(res);
  }],
  remove: [(req, res) => {
    res.setHeader("X-A", "a");
    res.setHeader("X-B", "b");
    res.removeHeader(req.url!.slice(1));
    res.setHeader("X-C", "c");
    res.end("r");
  }, ["/x-a", "/Date", "/Connection"].map((path) => get(path))],
  "writeHead merges": [(_, res) => {
    res.setHeader("X-A", "a");
    res.setHeader("X-B", "b");
    res.writeHead(201, { "x-a": "new", "X-C": "c" });
    res.end("m");
  }],
  "writeHead with a length": [(_, res) => {
    res.setHeader("X-A", "a");
    res.writeHead(200, { "Content-Length": 2 });
    res.end("ok");
  }],
  status: [(req, res) => {
    res.statusCode = Number(req.url!.slice(1));
    res.setHeader("X-A", "a");
    res.end("body");
  }, ["/201", "/204", "/404", "/304", "/500", "/299"].map((path) => get(path))],
  "status message": [(_, res) => {
    res.statusMessage = "Fine";
    res.setHeader("X-A", "a");
    res.end("m");
  }],
  "status between, message last": [(req, res) => {
    res.setHeader("X-A", "a");
    res.statusCode = 201;
    res.setHeader("X-B", "b");
    if (req.url === "/m") res.statusMessage = "Made";
    res.end("s");
    note("  keys", Object.keys(res).filter((key) => key.startsWith("status")).join());
    state(res);
  }, [get("/m"), get("/n")]],
  "status, then writeHead": [(_, res) => {
    res.statusCode = 404;
    res.writeHead(202, { "X-A": "a", "Content-Length": 1 });
    res.end("w");
    note("  keys", Object.keys(res).filter((key) => key.startsWith("status")).join());
    state(res);
  }],
  "a header read before each write": [(_, res) => {
    for (const name of ["Vary", "vary", "X-A", "VARY"]) {
      note("  was", res.getHeader(name), res.hasHeader(name));
      res.setHeader(name, name + (res.getHeader(name) ?? ""));
    }
    res.appendHeader("vary", "more");
    headers(res);
    res.end("v");
  }],
  "own keys and methods": [(req, res) => {
    const { writeHead, end } = res;
    Object.assign(res, { locals: { a: 1 } });
    res.setHeader("X-A", "a");
    if (req.url === "/head") {
      res.setHeader("Content-Length", 3);
      res.writeHead = function (this: http.ServerResponse, ...args: unknown[]) {
        note("  own writeHead", args[0]);
        this.setHeader("X-Late", "1");
        return (writeHead as Function).apply(this, args);
      } as never;
    } else {
      res.end = function (this: http.ServerResponse, ...args: unknown[]) {
        this.setHeader("X-End", "1");
        return (end as Function).apply(this, args);
      } as never;
    }
    res.end("own");
  }, [get("/head"), get("/end")]],
  "own prototype and accessor": [(req, res) => {
    if (req.url === "/proto") {
      Object.setPrototypeOf(res, Object.create(http.ServerResponse.prototype, {
        hello: { value() { return this.setHeader("X-Hello", "1"); } },
      }));
      (res as never as { hello(): void }).hello();
    } else {
      Object.defineProperty(res, "statusCode", { get: () => 202, set() {}, configurable: true });
    }
    res.setHeader("X-A", "a");
    res.end("p");
  }, [get("/proto"), get("/accessor")]],
  "own date, no date": [(req, res) => {
    if (req.url === "/own") res.setHeader("date", "then");
    else res.sendDate = false;
    res.setHeader("X-A", "a");
    res.end("d");
  }, [get("/own"), get("/none")]],
  "own length": [(req, res) => {
    res.setHeader("content-length", req.url === "/text" ? "4" : 4);
    res.setHeader("X-A", "a");
    res.end("four");
  }, [get("/text"), get("/number")]],
  "strict length": [(_, res) => {
    res.strictContentLength = true;
    res.setHeader("Content-Length", 3);
    note("  end", attempt(() => void res.end("four")));
    res.socket!.destroy();
  }, [get()]],
  "own connection": [(_, res) => {
    res.setHeader("Connection", "close");
    res.end("c");
  }],
  HEAD: [(_, res) => {
    res.setHeader("X-A", "a");
    res.end("hidden");
  }, [get("/", "", "HEAD"), get()]],
  "HTTP/1.0": [(_, res) => {
    res.setHeader("X-A", "a");
    res.end("old");
  }, [get("/", "", "GET", "1.0")]],
  "asked to close": [(_, res) => {
    res.setHeader("X-A", "a");
    res.end("bye");
  }, [get("/", "Connection: close\r\n")]],
  "no body": [(req, res) => {
    res.setHeader("X-A", "a");
    if (req.url === "/none") res.end();
    else if (req.url === "/empty") res.end("");
    else res.end(Buffer.alloc(0));
  }, [get("/none"), get("/empty"), get("/buffer")]],
  bytes: [(req, res) => {
    res.setHeader("X-A", "a");
    res.end(req.url === "/view" ? new Uint8Array([64, 65, 66]).subarray(1) : Buffer.from(chinese));
  }, [get("/view"), get("/buffer")]],
  "no body type": [(_, res) => {
    res.setHeader("X-A", "a");
    note("  number", attempt(() => void res.end(5 as never)));
    note("  object", attempt(() => void res.end({} as never)));
    res.end("ok");
  }],
  callback: [(_, res) => {
    res.on("finish", () => note("  finish"));
    res.setHeader("X-A", "a");
    res.end("cb", () => note("  callback", res.writableFinished));
  }],
  "write, flush": [(req, res) => {
    res.setHeader("X-A", "a");
    if (req.url === "/write") res.write("one");
    else res.flushHeaders();
    res.end("two");
  }, [get("/write"), get("/flush")]],
  chained: [(_, res) => {
    note("  same", res.setHeader("X-A", "a") === res);
    note("  same", res.setHeader("X-B", "b").setHeader("X-C", "c").end("ch") === res);
  }],
  "setHeaders, appendHeader": [(_, res) => {
    res.setHeader("X-A", "a");
    res.setHeaders(new Map([["X-M", "m"]]));
    res.appendHeader("X-A", "more");
    res.end("s");
  }],
  "in a later turn": [(_, res) => {
    res.setHeader("X-A", "a");
    setImmediate(() => {
      res.setHeader("X-B", "b");
      res.end("later");
    });
  }],
  "last request of a connection": [(_, res) => {
    res.setHeader("X-A", "a");
    res.end("m");
  }, same(2), { keepAliveTimeout: 0 }],
  "after a request body": [(req, res) => {
    let n = 0;
    req.on("data", (chunk: Buffer) => (n += chunk.length));
    req.on("end", () => {
      res.setHeader("X-A", "a");
      res.end("got " + n);
    });
  }, ["POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\nhello", get()]],
  "collections between": [(req, res) => {
    res.setHeader("X-A", "a" + req.url);
    let junk: unknown[] = [];
    for (let i = 0; i < 60_000; i++) junk.push({ i, s: "x" + i });
    res.setHeader("X-B", "b" + junk.length);
    junk = Array.from({ length: 50_000 }, (_, i) => [i]);
    res.end("c" + junk.length);
  }, Array.from({ length: 6 }, (_, i) => get("/" + i))],
  // The program keeps the text of every answer; later answers must not write into it.
  "large, kept": [(req, res) => {
    const n = Number(req.url!.slice(1));
    const text = JSON.stringify({ n, list: Array(n).fill((n % 2 ? chinese : "abcdefghi") + n) });
    kept.push(text);
    res.setHeader("Content-Type", "application/json");
    res.end(text);
  }, [90_000, 90_001, 60_000, 90_002, 45_001, 90_003].map((n) => get("/" + n))],
};

function hash(bytes: Uint8Array) {
  let h = 2166136261;
  for (let i = 0; i < bytes.length; i++) h = Math.imul(h ^ bytes[i], 16777619);
  return (h >>> 0).toString(16);
}

/** The bytes of one whole answer at the start of `got`, or 0. */
function answerLength(got: Buffer, request: string) {
  const end = got.indexOf("\r\n\r\n");
  if (end < 0) return 0;
  const head = got.toString("latin1", 0, end + 2);
  if (request.startsWith("HEAD") || / (204|304) /.test(head.split("\r\n")[0])) return end + 4;
  const length = /\r\ncontent-length: (\d+)\r\n/i.exec(head);
  if (length) return got.length >= end + 4 + Number(length[1]) ? end + 4 + Number(length[1]) : 0;
  if (!/\r\ntransfer-encoding: chunked\r\n/i.test(head)) return 0;
  const last = got.indexOf("0\r\n\r\n", end + 4);
  return last < 0 ? 0 : last + 5;
}

function exchange(port: number, requests: string[]) {
  return new Promise<void>((resolve) => {
    let got = Buffer.alloc(0);
    let at = 0;
    const socket = net.connect(port, "127.0.0.1", () => socket.write(requests[0]));
    const show = (bytes: Buffer) => {
      const cut = bytes.indexOf("\r\n\r\n") + 4;
      const head = bytes.toString("latin1", 0, cut).replace(/Date: [A-Z].*?GMT/, "Date: *");
      const body = bytes.subarray(cut);
      const text = body.length < 300 ? JSON.stringify(body.toString()) : `${body.length} ${hash(body)}`;
      note(" ", JSON.stringify(head), text);
    };
    socket.on("data", (chunk) => {
      got = Buffer.concat([got, chunk]);
      for (let n; at < requests.length && (n = answerLength(got, requests[at])); ) {
        show(got.subarray(0, n));
        got = got.subarray(n);
        if (++at < requests.length) socket.write(requests[at]);
        // One more turn for the callbacks of the answer.
        else setTimeout(() => socket.destroy(), 20);
      }
    });
    socket.on("error", () => {});
    socket.on("close", () => {
      if (got.length) show(got);
      note("  answers", at);
      resolve();
    });
  });
}

for (const [name, [handler, requests = same(2), options = {}]] of Object.entries(cases)) {
  note(name);
  const server = http.createServer(options, handler);
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  await exchange((server.address() as net.AddressInfo).port, requests);
  server.closeAllConnections();
  await new Promise<void>((resolve) => server.close(() => resolve()));
}
note("kept", ...kept.map((text) => `${text.length} ${hash(Buffer.from(text))} ${text.slice(0, 12)}`));

// A prototype method that the program replaced is the one that runs.
const own = http.ServerResponse.prototype.writeHead;
http.ServerResponse.prototype.writeHead = function (this: http.ServerResponse, ...args: unknown[]) {
  note("replaced writeHead", args[0]);
  return (own as Function).apply(this, args);
} as never;
const server = http.createServer((_, res) => {
  res.setHeader("X-A", "a");
  res.end("proto");
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const answer = await fetch(`http://127.0.0.1:${(server.address() as net.AddressInfo).port}`);
note(answer.status, answer.headers.get("x-a"), await answer.text());
server.close();
server.closeAllConnections();
console.log(notes.join("\n"));
