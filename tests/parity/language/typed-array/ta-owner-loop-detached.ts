// Indexed-owner loop regions over a typed array whose buffer was
// detached before the loop by a route the facts may miss (the `buffer`
// getter taken from %TypedArray%.prototype and called on the view). Node:
// a detached view has length 0, reads give undefined, writes are dropped.
const G: any = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), "buffer")!.get;
const sink: Float64Array[] = [];
function churn(): void { for (let i = 0; i < 64; i++) sink[i & 15] = new Float64Array(1024).fill(7); }
function bad(): number { let b = 0; for (const a of sink) for (let i = 0; i < a.length; i++) if (a[i] !== 7) b++; return b; }

function rdLen8(): string {
  const t = new Uint8Array(8);
  for (let i = 0; i < 8; i++) t[i] = i + 1;
  G.call(t).transfer();
  let s = 0;
  for (let i = 0; i < t.length; i++) s += t[i];
  return "rdLen8 s=" + s + " len=" + t.length;
}
function rdConst8(): string {
  const t = new Uint8Array(8);
  for (let i = 0; i < 8; i++) t[i] = i + 1;
  G.call(t).transfer();
  let s = 0;
  for (let i = 0; i < 8; i++) s += t[i];
  return "rdConst8 s=" + s;
}
function wrConst8(): string {
  const t = new Uint8Array(8);
  G.call(t).transfer();
  for (let i = 0; i < 8; i++) t[i] = 9;
  return "wrConst8 t0=" + t[0] + " len=" + t.length;
}
function wrLen8(): string {
  const t = new Uint8Array(8);
  G.call(t).transfer();
  for (let i = 0; i < t.length; i++) t[i] = 9;
  return "wrLen8 t0=" + t[0] + " len=" + t.length;
}
function rdLenBig(): string {
  const t = new Float64Array(1024);
  for (let i = 0; i < 1024; i++) t[i] = 1;
  G.call(t).transfer();
  churn();
  let s = 0;
  for (let i = 0; i < t.length; i++) s += t[i];
  return "rdLenBig s=" + s + " len=" + t.length;
}
function rdConstBig(): string {
  const t = new Float64Array(1024);
  for (let i = 0; i < 1024; i++) t[i] = 1;
  G.call(t).transfer();
  churn();
  let s = 0;
  for (let i = 0; i < 1024; i++) s += t[i];
  return "rdConstBig s=" + s;
}
function wrConstBig(): string {
  const t = new Float64Array(1024);
  G.call(t).transfer();
  churn();
  for (let i = 0; i < 1024; i++) t[i] = 1e9;
  return "wrConstBig bad=" + bad() + " len=" + t.length;
}
function wrLenBig(): string {
  const t = new Float64Array(1024);
  G.call(t).transfer();
  churn();
  for (let i = 0; i < t.length; i++) t[i] = 1e9;
  return "wrLenBig bad=" + bad() + " len=" + t.length;
}
function rwConstBig(): string {
  const t = new Float64Array(1024);
  for (let i = 0; i < 1024; i++) t[i] = 2;
  G.call(t).transfer();
  churn();
  for (let i = 0; i < 1024; i++) t[i] = t[i] * 3 + 1;
  return "rwConstBig bad=" + bad() + " t5=" + t[5];
}
function rdU8Big(): string {
  const t = new Uint8Array(8192);
  for (let i = 0; i < 8192; i++) t[i] = 1;
  G.call(t).transfer();
  churn();
  let s = 0;
  for (let i = 0; i < t.length; i++) s += t[i];
  return "rdU8Big s=" + s + " len=" + t.length;
}
function two8(): string {
  const t = new Uint8Array(8), u = new Uint8Array(8);
  for (let i = 0; i < 8; i++) u[i] = i;
  G.call(t).transfer();
  for (let i = 0; i < 8; i++) t[i] = u[i] + 1;
  return "two8 t0=" + t[0] + " u7=" + u[7];
}
function twoBig(): string {
  const t = new Float64Array(1024), u = new Float64Array(1024);
  for (let i = 0; i < 1024; i++) u[i] = i;
  G.call(t).transfer();
  churn();
  for (let i = 0; i < 1024; i++) t[i] = u[i] + 1;
  return "twoBig bad=" + bad() + " u1023=" + u[1023];
}
function twoU8Big(): string {
  const t = new Uint8Array(8192), u = new Uint8Array(8192);
  for (let i = 0; i < 8192; i++) u[i] = i & 127;
  G.call(t).transfer();
  churn();
  let s = 0;
  for (let i = 0; i < 8192; i++) s += t[i] + u[i];
  return "twoU8Big s=" + s;
}
function wrConstU8Big(): string {
  const t = new Uint8Array(8192);
  G.call(t).transfer();
  churn();
  for (let i = 0; i < 8192; i++) t[i] = 200;
  return "wrConstU8Big bad=" + bad() + " len=" + t.length;
}
for (const f of [rdLen8, rdConst8, wrConst8, wrLen8, rdLenBig, rdConstBig, wrConstBig, wrLenBig, rwConstBig, rdU8Big, two8, twoBig, twoU8Big, wrConstU8Big]) {
  try { console.log(f()); } catch (e) { console.log(f.name + " threw " + (e as Error).name); }
}
