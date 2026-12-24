// The methods of a source, a sink and a transformer run with that object as
// `this`; a strategy's size() runs without one (#17933).
const seen = (n: string, o: any, t: any) => console.log(n, o === t ? "this is the object" : typeof t);
class Src { n = 0; start(_c: any) { this.n = 5; } pull(c: any) { if (this.n < 7) c.enqueue(this.n++); else c.close(); } }
for await (const v of new ReadableStream(new Src() as any) as any) console.log(v);

const src: any = { start() { seen("source start", src, this); }, pull(c: any) { seen("source pull", src, this); c.enqueue(1); }, cancel() { seen("source cancel", src, this); } };
const r = new ReadableStream(src).getReader(); await r.read(); await r.cancel();
const sink: any = { start() { seen("sink start", sink, this); }, write() { seen("sink write", sink, this); }, close() { seen("sink close", sink, this); }, abort() { seen("sink abort", sink, this); } };
const w = new WritableStream(sink).getWriter(); await w.write(1); await w.close(); await new WritableStream(sink).abort();
const tr: any = { start() { seen("transformer start", tr, this); }, transform(x: any, c: any) { seen("transformer transform", tr, this); c.enqueue(x); }, flush() { seen("transformer flush", tr, this); }, cancel() { seen("transformer cancel", tr, this); } };
const t = new TransformStream(tr); const tw = t.writable.getWriter(); tw.write(1); tw.close(); for await (const _ of t.readable as any);
await new TransformStream(tr).readable.cancel();
const st: any = { highWaterMark: 1, size() { seen("strategy size", st, this); return 1; } }; new ReadableStream({ start(c) { c.enqueue(1); } }, st);

// A literal keeps its other members too.
const inline = new ReadableStream({ left: 2, pull(this: any, c: any) { this.left-- > 0 ? c.enqueue(this.left) : c.close(); } } as any);
for await (const v of inline as any) console.log("inline", v);
const got: any[] = [];
const iw = new WritableStream({ all: got, write(this: any, x: any) { this.all.push(x); }, close(this: any) { this.all.push("end"); } } as any).getWriter();
await iw.write(1); await iw.close();
const it = new TransformStream({ sum: 0, transform(this: any, x: any) { this.sum += x; }, flush(this: any, c: any) { c.enqueue(this.sum); } } as any);
const itw = it.writable.getWriter(); itw.write(2); itw.write(3); itw.close();
for await (const v of it.readable as any) got.push(v);
console.log(got);

class Base { log: string[] = []; write(x: any) { this.log.push("w" + x); } }
class Sink extends Base { close() { this.log.push("closed"); } }
const s = new Sink(); const sw = new WritableStream(s as any).getWriter(); sw.write(1); await sw.close(); console.log(s.log);
class MyReadable extends ReadableStream { constructor() { const o: any = { n: 1, pull(c: any) { this.n < 3 ? c.enqueue(this.n++) : c.close(); } }; super(o); } }
for await (const v of new MyReadable() as any) console.log("subclass", v);
