// `setHeader` and `end(body)` without `writeHead`: the exact bytes of the
// answer, and what the response says of its headers before and after. Then
// headers, values and orders of calls that have a say in the framing or throw.
import * as http from "node:http";
import * as net from "node:net";

type Answer = (res: http.ServerResponse) => void;
const show = (x: unknown): string => JSON.stringify(x) ?? "undefined";
function many(res: http.ServerResponse, count: number): void {
  for (let i = 0; i < count; i++) res.setHeader(`X-Field-${i}`, i % 2 === 0 ? i : `value ${i}`);
}

const exact: Record<string, Answer> = {
  one: (res) => { res.setHeader("Content-Type", "text/plain"); res.end("hello"); },
  "short name and value": (res) => { res.setHeader("A", "b"); res.setHeader("ETag", ""); res.end("hello"); },
  numbers: (res) => { res.setHeader("X-Zero", 0); res.setHeader("X-Big", 2 ** 53 - 1); res.end("ok"); },
  "the last spelling in the first place": (res) => {
    res.setHeader("x-a", "1");
    res.setHeader("X-B", "2");
    res.setHeader("X-A", "3");
    res.end("ok");
  },
  "its own length": (res) => { res.setHeader("Content-Length", 5); res.setHeader("X-A", "1"); res.end("hello"); },
  "its own length as text": (res) => { res.setHeader("content-length", "5"); res.end("hello"); },
  "its own date": (res) => { res.setHeader("Date", "Thu, 01 Jan 1970 00:00:00 GMT"); res.end("hello"); },
  "a status": (res) => { res.statusCode = 404; res.setHeader("X-A", "1"); res.end("no"); },
  "no body": (res) => { res.setHeader("X-A", "1"); res.end(); },
  buffer: (res) => { res.setHeader("X-A", "1"); res.end(Buffer.from([1, 2, 3])); },
  "a long body": (res) => { res.setHeader("X-A", "1"); res.end("x".repeat(70_000)); },
  "sixteen headers": (res) => { many(res, 16); res.end("ok"); },
  chained: (res) => { res.setHeader("X-A", "1").setHeader("X-B", "2").end("ok"); },
  "a value made while it runs": (res) => {
    for (let i = 0; i < 12; i++) res.setHeader(["x", "made", i].join("-"), ["v", i * 7].join(":"));
    res.end(["o", "k"].join(""));
  },
};
const gists: Record<string, Answer> = {
  "seventeen headers": (res) => { many(res, 17); res.end("ok"); },
  "forty headers": (res) => { many(res, 40); res.end("ok"); },
  "one removed": (res) => { many(res, 3); res.removeHeader("x-field-1"); res.setHeader("X-Last", "1"); res.end("ok"); },
  "a list": (res) => { res.setHeader("X-A", "1"); res.setHeader("Set-Cookie", ["a=1", "b=2"]); res.end("ok"); },
  "one added to": (res) => { res.setHeader("X-A", "1"); res.appendHeader("X-A", "2"); res.appendHeader("X-B", "3"); res.end("ok"); },
  fraction: (res) => { res.setHeader("X-A", 1.5); res.setHeader("X-B", -3); res.setHeader("X-C", NaN); res.end("ok"); },
  "truth and null": (res) => { res.setHeader("X-A", true as never); res.setHeader("X-B", null as never); res.end("ok"); },
  latin: (res) => { res.setHeader("X-A", "caf\u00e9"); res.end("ok"); },
  "latin before bytes": (res) => { res.setHeader("X-A", "caf\u00e9"); res.end(Buffer.from("ok")); },
  close: (res) => { res.setHeader("X-A", "1"); res.setHeader("Connection", "close"); res.end("ok"); },
  chunked: (res) => { res.setHeader("Transfer-Encoding", "chunked"); res.end("ok"); },
  "write first": (res) => { res.setHeader("X-A", "1"); res.write("a"); res.end("b"); },
  "writeHead behind it": (res) => { res.setHeader("X-A", "1"); res.setHeader("X-B", "1"); res.writeHead(201, { "x-a": "2", "Content-Length": 2 }); res.end("ok"); },
  "writeHead without headers": (res) => { res.setHeader("X-A", "1"); res.writeHead(202); res.end("ok"); },
  "many at once": (res) => { res.setHeader("X-A", "1"); res.setHeaders(new Map([["x-b", "2"], ["x-c", "3"]])); res.end("ok"); },
  "status 304": (res) => { res.setHeader("ETag", "x"); res.statusCode = 304; res.end(); },
  "sent early": (res) => { res.setHeader("X-A", "1"); res.flushHeaders(); res.end("ok"); },
};

let current: Answer = () => {};
let last: http.ServerResponse;
const server = http.createServer((_req, res) => { last = res; current(res); });

function ask(port: number, request: string): Promise<string> {
  return new Promise((done) => {
    const socket = net.connect(port, "127.0.0.1", () => socket.end(request));
    let all = "";
    socket.on("data", (d) => { all += d.toString("latin1"); });
    socket.on("close", () => done(all));
    socket.on("error", () => {});
  });
}
const undated = (text: string): string => text.replace(/Date: (?!Thu, 01 Jan 1970)[^\r]*GMT/g, "Date: D");

/** What does not depend on the order of the fields or on the framing. */
function gist(all: string): string {
  const end = all.indexOf("\r\n\r\n");
  const [status, ...fields] = undated(all.slice(0, end)).split("\r\n");
  const chunked = fields.includes("Transfer-Encoding: chunked");
  const body = all.slice(end + 4);
  const text = chunked ? body.split("\r\n").filter((_, i) => i % 2 === 1).join("") : body;
  return show([status, fields.filter((f) => !/^(Content-Length|Transfer-Encoding)/i.test(f)).sort(), text]);
}

function state(res: http.ServerResponse): string {
  return show([res.getHeaderNames(), res.getHeaders(), res.hasHeader("X-A"), res.getHeader("x-a"), res.getHeader("none")]);
}

async function main(): Promise<void> {
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
  const port = (server.address() as net.AddressInfo).port;
  const get = "GET / HTTP/1.1\r\nHost: x\r\n\r\n";
  for (const [name, answer] of Object.entries(exact)) {
    current = answer;
    const all = undated(await ask(port, get));
    const r = last as http.ServerResponse & { _header: string; _contentLength: number };
    const head = all.slice(0, all.indexOf("\r\n\r\n") + 4);
    console.log(name, show(all.length > 1500 ? `${head} ${all.length}` : all));
    console.log("  ", r.statusCode, r.headersSent, r.writableFinished, r._contentLength, undated(r._header) === head, state(r));
  }
  // A length that is not the body's is sent as it is, or refused.
  for (const length of [3, "7", "05"]) {
    for (const strict of [false, true]) {
      current = (res) => {
        res.strictContentLength = strict;
        res.setHeader("Content-Length", length);
        try { res.end("hello"); } catch (e) { console.log((e as NodeJS.ErrnoException).code); res.destroy(); }
      };
      console.log("length", show(length), strict, show(undated(await ask(port, get))));
    }
  }
  current = exact.one;
  console.log("two at once", show(undated(await ask(port, get + get))));
  for (const [name, answer] of Object.entries(gists)) {
    current = answer;
    console.log(name, gist(await ask(port, get)), state(last));
  }

  // What a program reads before the head, with and without other calls between.
  current = (res) => {
    const seen: unknown[] = [res.getHeader("x-a"), res.hasHeader("X-A")];
    res.setHeader("X-A", "1");
    res.setHeader("X-Number", 7);
    seen.push(res.getHeader("X-a"), typeof res.getHeader("x-number"), res.hasHeader("x-A"), res.hasHeader("X-B"), res.headersSent);
    seen.push(res.getHeaderNames());
    res.setHeader("X-B", "2");
    seen.push(state(res));
    res.end(show(seen));
  };
  console.log("read", gist(await ask(port, get)));

  // A call that throws leaves what was there. Each on a response of its own,
  // which nothing else has touched.
  const throwing: Record<string, Answer> = {
    "a name with a space": (res) => { res.setHeader("X A", "1"); },
    "an empty name": (res) => { res.setHeader("", "1"); },
    "no value": (res) => { res.setHeader("X-A", undefined as never); },
    "a second line": (res) => { res.setHeader("X-A", "a\r\nX-Evil: 1"); },
    "a short second line": (res) => { res.setHeader("X-A", "a\nb"); },
    "a control character": (res) => { res.setHeader("X-A", "a\u0001"); },
    "the delete character": (res) => { res.setHeader("X-A", "a\u007f"); },
    "beyond latin": (res) => { res.setHeader("X-A", "\u20ac"); },
    "behind writeHead": (res) => { res.writeHead(200); res.setHeader("X-A", "2"); },
    "behind writeHead with a length": (res) => { res.writeHead(200, { "Content-Length": 2 }); res.setHeader("X-A", "2"); },
    "behind the end": (res) => { res.end("ok"); res.setHeader("X-A", "2"); },
    "removed behind the end": (res) => { res.end("ok"); res.removeHeader("X-A"); },
  };
  for (const [name, call] of Object.entries(throwing)) {
    for (const before of [false, true]) {
      current = (res) => {
        if (before) res.setHeader("X-A", "1");
        let seen = "fine";
        try { call(res); } catch (e) { seen = show([(e as NodeJS.ErrnoException).code, (e as Error).message]); }
        console.log(name, before, seen, state(res));
        if (!res.writableEnded) res.end("ok");
      };
      console.log("  ", gist(await ask(port, get)));
    }
  }

  const small: Answer = (res) => { res.setHeader("X-A", "1"); res.end("ok"); };
  current = small;
  console.log("HEAD", gist(await ask(port, "HEAD / HTTP/1.1\r\nHost: x\r\n\r\n")));
  console.log("HTTP/1.0", gist(await ask(port, "GET / HTTP/1.0\r\n\r\n")));
  console.log("asked to close", gist(await ask(port, "GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")));

  // A replaced method is called.
  const proto = http.ServerResponse.prototype;
  const real = proto.setHeader;
  proto.setHeader = function (this: http.ServerResponse, name: string, value: never) {
    return real.call(this, `${name}-Seen`, value);
  } as typeof proto.setHeader;
  console.log("prototype's setHeader", gist(await ask(port, get)));
  proto.setHeader = real;
  console.log("as before", gist(await ask(port, get)));
  await new Promise<void>((done) => server.close(() => done()));
}
await main();
