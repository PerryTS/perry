// What the methods that change an ArrayBuffer return (ECMA-262): `resize`
// (25.1.6.6) and `grow` (25.2.5.3) undefined, `transfer` (25.1.6.8) and
// `transferToFixedLength` (25.1.6.9) a new ArrayBuffer.
function show(name: string, v: any) {
  console.log(name, v === undefined, typeof v);
}

function sizes() {
  const r: any = new ArrayBuffer(8, { maxByteLength: 16 });
  const x = r.resize(12);
  show("resize", x);
  console.log(r.byteLength, r.maxByteLength, r.resizable);
  const g: any = new SharedArrayBuffer(8, { maxByteLength: 16 });
  const y = g.grow(16);
  show("grow", y);
  console.log(g.byteLength, g.growable);
  if (r.resize(4)) console.log("never");
  console.log(String(g.grow(16)), r.byteLength);
}
sizes();

function moves() {
  const b: any = new ArrayBuffer(8);
  b.tag = "first";
  new Uint8Array(b)[1] = 5;
  const c = b.transfer();
  console.log(c === b, c.tag, b.tag, c.byteLength, b.byteLength, b.detached, c.detached);
  console.log(new Uint8Array(c)[1]);
  const d = c.transfer(4);
  const e = d.transferToFixedLength(16);
  console.log(d === c, e === d, d.byteLength, e.byteLength, e.resizable, new Uint8Array(e)[1]);
}
moves();

function keeps() {
  const b: any = new ArrayBuffer(4, { maxByteLength: 8 });
  const c = b.transfer();
  console.log(c.resizable, c.maxByteLength, c.resize(8), c.byteLength);
  const v = new Uint8Array(c);
  c.resize(2);
  console.log(v.length, c.transferToFixedLength().resizable, v.length);
}
keeps();

function refuses() {
  const f: any = new ArrayBuffer(4);
  const r: any = new ArrayBuffer(4, { maxByteLength: 8 });
  const g: any = new SharedArrayBuffer(4, { maxByteLength: 8 });
  const tries: [string, () => any][] = [
    ["resize fixed", () => f.resize(2)],
    ["resize past", () => r.resize(9)],
    ["grow past", () => g.grow(9)],
    ["grow back", () => g.grow(2)],
    ["transfer twice", () => { f.transfer(); return f.transfer(); }],
    ["resize gone", () => { r.transfer(); return r.resize(2); }],
  ];
  for (const [name, run] of tries) {
    try {
      console.log(name, run());
    } catch (e: any) {
      console.log(name, e.name);
    }
  }
}
refuses();

let last: any = new ArrayBuffer(2);
for (let i = 0; i < 4; i++) {
  const next = last.transfer(last.byteLength + 1);
  if (next === last) console.log("same");
  last = next;
}
console.log(last.byteLength);
