// A response on a socket of the program's own keeps what is written until
// end(), whose chunk goes behind the parts before it.
import { ServerResponse } from "node:http";
import { Writable } from "node:stream";

const big = Buffer.alloc(9000, "b");
const cases: [string, (string | Buffer)[]][] = [
  ["end alone", ["only"]],
  ["a write and end", ["first ", "last"]],
  ["bytes and text", [Buffer.from([0xe9, 0]), "two ", Buffer.from("three")]],
  ["an empty end", ["first", ""]],
  ["an empty write", ["", "last"]],
  ["large parts", [big, Buffer.alloc(9000, "c")]],
];
function run(at: number) {
  if (at === cases.length) return;
  const [name, parts] = cases[at];
  const got: Buffer[] = [];
  const socket = new Writable({
    write(chunk, _encoding, done) {
      got.push(Buffer.from(chunk));
      done();
    },
  }) as any;
  const request = { method: "GET", httpVersionMajor: 1, httpVersionMinor: 1, headers: {} } as any;
  const res = new ServerResponse(request);
  res.assignSocket(socket);
  res.setHeader("Content-Length", Buffer.concat(parts.map((p) => Buffer.from(p))).length);
  for (const part of parts.slice(0, -1)) res.write(part);
  res.end(parts[parts.length - 1]);
  setTimeout(() => {
    const all = Buffer.concat(got).toString("latin1");
    const body = all.slice(all.indexOf("\r\n\r\n") + 4);
    const runs = body.replace(/(.)\1{99,}/g, (run, c) => `${run.length}x${c}`);
    console.log(name, body.length, JSON.stringify(runs));
    run(at + 1);
  }, 5);
}
run(0);
