// The coercion of an argument runs user code, which can drop the last
// reference to the (de)serializer and make the collector run. The call that
// is under way still uses the instance. A plain method call keeps its receiver
// alive by itself; `call`, `apply` and a bound function do not.
import v8 from "node:v8";
function churn(): number {
  let n = 0;
  let kept: unknown[] = [];
  for (let i = 0; i < 600_000; i++) {
    const o = { a: i, b: [i, i + 1], c: "k" + i };
    n += o.b.length;
    if (i % 1000 === 0) kept.push(o);
    if (kept.length > 100) kept = [];
  }
  return n;
}
const box: any = { held: null };
const dropping = (value: number) => ({ valueOf() { box.held = null; churn(); return value; } });
const proto: any = v8.Deserializer.prototype;
const forms: Record<string, (f: any, ...args: any[]) => any> = {
  call: (f, ...args) => f.call(box.held, ...args),
  apply: (f, ...args) => f.apply(box.held, args),
  bound: (f, ...args) => f.bind(box.held)(...args),
};
for (const [name, run] of Object.entries(forms)) {
  box.held = new v8.Deserializer(Buffer.from([1, 2, 3, 4]));
  try {
    console.log(name, "readRawBytes", run(proto.readRawBytes, dropping(3)));
  } catch (e: any) {
    console.log(name, "readRawBytes throws", e.message);
  }
  // The buffer is only on the stack of the call while the id is coerced.
  const s: any = new v8.Serializer();
  const bytes = new ArrayBuffer(4);
  s.transferArrayBuffer(7, bytes);
  s.writeValue(bytes);
  const reader = new v8.Deserializer(s.releaseBuffer());
  box.held = reader;
  run(proto.transferArrayBuffer, dropping(7), new Uint8Array([5, 8, 9]).buffer);
  console.log(name, "transferred", new Uint8Array(reader.readValue() as ArrayBuffer).join());
}
