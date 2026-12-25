// pipe() ends its destination through the end() that the destination has.
import { PassThrough, Readable, Transform, Writable } from "node:stream";

const sink = () => new Writable({ write(_chunk, _encoding, callback) { callback(); } });
const finished = (stream: Writable) => new Promise((resolve) => stream.on("finish", resolve));

const sources: [string, () => Readable][] = [
  ["from", () => Readable.from(["a", "b"])],
  ["read", () => new Readable({ read() { this.push("a"); this.push(null); } })],
  ["pass", () => new PassThrough().end("q")],
  ["later", () => {
    const stream = new Readable({ read() {} });
    setTimeout(() => { stream.push("x"); stream.push(null); }, 2);
    return stream;
  }],
];
for (const [name, source] of sources) {
  const target: any = sink();
  const end = target.end;
  target.end = function (...args: any[]) {
    console.log(name, "end()", args.length, this === target);
    return end.apply(this, args);
  };
  const done = finished(target);
  source().pipe(target);
  await done;
  console.log(name, "finish");
}

class Sink extends Writable {
  _write(_chunk: any, _encoding: any, callback: () => void) { callback(); }
  end(...args: any[]): any {
    console.log("subclass end()");
    return (super.end as any)(...args);
  }
}
const subclass = new Sink();
Readable.from(["x"]).pipe(subclass);
await finished(subclass);

class Echo extends Transform {
  _transform(chunk: any, _encoding: any, callback: any) { callback(null, chunk); }
  end(...args: any[]): any {
    console.log("transform end()");
    return (super.end as any)(...args);
  }
}
for await (const chunk of Readable.from(["x"]).pipe(new Echo())) console.log("echo", String(chunk));

const replaced: any = sink();
Readable.from(["y"]).pipe(replaced);
replaced.end = () => { console.log("set after pipe()"); return replaced; };
const kept: any = sink();
kept.end = () => { console.log("never called"); return kept; };
Readable.from(["y"]).pipe(kept, { end: false });
await new Promise((resolve) => setTimeout(resolve, 10));
console.log(replaced.writableEnded, kept.writableEnded);
