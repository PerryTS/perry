// Subclasses of the global Web Streams classes keep their streams working beside
// imported program classes of the same names.
import { ReadableStream as OwnReadableStream, WritableStream as OwnWritableStream, TransformStream as OwnTransformStream } from "./fixtures/native_named_classes.ts";
console.log(new OwnReadableStream().who());
const BaseR = ReadableStream, BaseW = WritableStream, BaseT = TransformStream;
class R1 extends ReadableStream { field = 1; }
class R2 extends ReadableStream { own: any; constructor(...args: any[]) { super(...args); this.own = 2; } }
const R3 = class extends ReadableStream { constructor(a?: any) { super(a); } };
class W1 extends WritableStream { field = 1; }
class W2 extends WritableStream { own: any; constructor(...args: any[]) { super(...args); this.own = 2; } }
const W3 = class extends WritableStream { constructor(a?: any) { super(a); } };
class T1 extends TransformStream { field = 1; }
class T2 extends TransformStream { own: any; constructor(...args: any[]) { super(...args); this.own = 2; } }
const T3 = class extends TransformStream { constructor(a?: any) { super(a); } };

async function drive(label: string, R: any, W: any, T: any) {
  const r = new R({ start(c: any) { c.enqueue("a"); c.enqueue("b"); c.close(); } });
  const seen: string[] = [];
  const w = new W({ write(v: string) { seen.push(v); }, close() { seen.push("closed"); } });
  const t = new T({ transform(v: string, c: any) { c.enqueue(v.toUpperCase()); } });
  console.log(label, r instanceof BaseR, w instanceof BaseW, t instanceof BaseT, "who" in r, r.locked);
  await r.pipeThrough(t).pipeTo(w);
  console.log(label, seen.join());
  const e = new R(), x = new T();
  console.log(label, typeof e.getReader().read, typeof x.readable.getReader, x.writable.locked, new W().locked);
}
await drive("implicit", R1, W1, T1);
await drive("explicit", R2, W2, T2);
await drive("expression", R3, W3, T3);
