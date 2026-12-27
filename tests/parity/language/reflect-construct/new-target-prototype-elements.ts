// Index and named accesses that leave the array's own properties go on at the
// prototype the array was made with.
const log: string[] = [];
function F(this: any) {}
const p: any = Object.create(Array.prototype);
F.prototype = p;
{
  p[5] = "five of the prototype";
  p[0] = "zero of the prototype";
  Object.defineProperty(p, 7, {
    get() { log.push("get 7"); return "seven"; },
    set(v: any) { log.push("set 7 " + v); },
  });
  Object.defineProperty(p, "named", {
    get() { log.push("get named"); return "n"; },
    set(v: any) { log.push("set named " + v); },
  });
}
function past() {
  const a: any = Reflect.construct(Array, [1, 2, 3], F as any);
  console.log("past the end", a[5], a[0], a[3], a[7], a.length);
}
function hole() {
  const a: any = Reflect.construct(Array, [3], F as any);
  console.log("hole", a[0], a[1], a.length);
}
function loop() {
  const a: any = Reflect.construct(Array, [1, 2, 3], F as any);
  let out = "";
  for (let i = 0; i < 8; i++) out += String(a[i]) + ",";
  console.log("loop", out);
}
function loopLength() {
  const a: any = Reflect.construct(Array, [3], F as any);
  let out = "";
  for (let i = 0; i < a.length; i++) out += String(a[i]) + ",";
  console.log("loop to length", out);
}
function store() {
  const a: any = Reflect.construct(Array, [1, 2, 3], F as any);
  a[7] = "x";
  console.log("store", a.length, a[7]);
  a[4] = 1;
  console.log("store past", a.length);
}
function storeLoop() {
  const a: any = Reflect.construct(Array, [1, 2, 3], F as any);
  for (let i = 0; i < 9; i++) a[i] = i;
  console.log("store loop", a.length, a[7], a[8], a[5]);
}
function named() {
  const a: any = Reflect.construct(Array, [], F as any);
  a.named = 3;
  console.log("named", a.named, Object.keys(a).length);
}
class Holder {
  f: any;
  constructor(f: any) { this.f = f; }
  at(k: number) { return this.f[k] ?? "default"; }
}
function field() {
  const h = new Holder(Reflect.construct(Array, [1, 2, 3], F as any));
  console.log("field", h.at(1), h.at(5), h.at(6));
}
function lengthMoves() {
  // The accessors change the length of the array the loop walks.
  function G(this: any) {}
  const q: any = Object.create(Array.prototype);
  G.prototype = q;
  const a: any = Reflect.construct(Array, [4], G as any);
  Object.defineProperty(q, 1, { get() { a.length = 2; return "g"; } });
  let n = 0;
  for (let i = 0; i < a.length; i++) { a[i]; n++; }
  const b: any = Reflect.construct(Array, [6], G as any);
  Object.defineProperty(q, 2, { set(v: any) { b.length = 3; } });
  let k = 0;
  for (let i = 0; i < b.length; i++) { if (i !== 1) b[i] = i; k++; }
  console.log("length moves", n, a.length, k, b.length, walk(a), walk([1, 2]));
}
function walk(x: any) {
  let s = "";
  for (let i = 0; i < x.length; i++) s += typeof x[i] + ",";
  return s;
}
past(); hole(); loop(); loopLength(); store(); storeLoop(); named(); field(); lengthMoves();
console.log(log.join(";"));
const plain: any = [1, 2, 3];
console.log(plain[5], plain[0], new Holder([1]).at(5));
export {};
