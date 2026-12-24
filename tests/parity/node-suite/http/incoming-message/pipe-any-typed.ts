// #10670: a client IncomingMessage reached only through `any` -- the shape an
// npm package has after type stripping -- exposes `pipe` as a function, returns
// the destination from `res.pipe(dest)`, and delivers the body into it. The
// gap lane runs this case without auto-optimize and the full-tier parity job
// runs it with auto-optimize, the two modes the issue names.
//
// Reading a Readable method as a property must agree with calling it:
// `typeof`, `in`, and a detached `const p = res.pipe; p.call(res, dest)`.
import * as http from "node:http";
import { Writable } from "node:stream";

function pipeInto(response: any, dest: any): any {
  return response.pipe(dest);
}

const methods = [
  "on",
  "once",
  "addListener",
  "off",
  "removeListener",
  "emit",
  "pipe",
  "unpipe",
  "read",
  "pause",
  "resume",
  "setEncoding",
  "destroy",
];

const server = http.createServer((_req, res) => {
  res.end("hello-pipe\n");
});
server.listen(0, "127.0.0.1", () => {
  const port = (server.address() as any).port;
  const get: any = (http as any).get;
  get(`http://127.0.0.1:${port}/`, (res: any) => {
    console.log("typeof pipe:", typeof res.pipe);
    for (const name of methods) {
      console.log(name, typeof res[name], name in res);
    }
    console.log("dot typeof on/once/emit/unpipe:", typeof res.on, typeof res.once, typeof res.emit, typeof res.unpipe);

    const bodies: string[] = [];
    let finished = 0;
    const makeSink = (label: string): any => {
      const chunks: string[] = [];
      const sink: any = new Writable({
        write(chunk: any, _encoding: any, callback: any) {
          chunks.push(String(chunk));
          callback();
        },
      });
      sink.on("finish", () => {
        bodies.push(label + ": " + JSON.stringify(chunks.join("")));
        finished += 1;
        if (finished === 2) {
          bodies.sort();
          for (const line of bodies) console.log(line);
          server.close();
        }
      });
      return sink;
    };
    const sink = makeSink("piped");
    const returned = pipeInto(res, sink);
    console.log("pipe returns destination:", returned === sink);

    const detachedSink = makeSink("detached");
    const p = res.pipe;
    console.log("detached pipe returns destination:", p.call(res, detachedSink) === detachedSink);
  }).on("error", (e: any) => {
    console.log("error:", e && e.message);
    server.close();
  });
});
