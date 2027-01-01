// Many constructors with one instance each, over several collections: an instance keeps its
// prototype and its keys whenever it was born (ECMA-262 10.2.2, 10.1.1). Each prototype is held
// by the function's instance and by `protos`; each layout by the one instance alone.
function make(i: number) {
  function F(this: any, n: number) { this.x = n; this.y = i; }
  F.prototype.tag = function () { return i; };
  return F as any;
}
const keep: any[] = [], protos: any[] = [];
let lostProto = 0, lostKey = 0, lostMethod = 0;
function look() {
  for (let k = 0; k < keep.length; k++) {
    const o = keep[k];
    if (Object.getPrototypeOf(o) !== protos[k]) lostProto++;
    if (o.x !== o.y || Object.keys(o).join() !== "x,y") lostKey++;
    if (typeof o.tag !== "function" || o.tag() !== o.x) lostMethod++;
  }
}
for (let i = 0; i < 240000; i++) {
  const F = make(i);
  keep.push(new F(i)); protos.push(F.prototype);
  if (keep.length > 60000) { keep.splice(0, 30000); protos.splice(0, 30000); }
  if (i % 40000 === 39999) look();
}
console.log("instances", keep.length, "lost", lostProto, lostKey, lostMethod);

// The same for objects whose layout only a JSON text gave.
const parsed: any[] = [];
let lostJson = 0;
for (let r = 0; r < 60; r++) {
  let text = "{";
  for (let k = 0; k < 400; k++) text += (k ? "," : "") + '"r' + r + "_" + k + '":' + k;
  parsed.push(JSON.parse(text + "}"));
  const waste: any[] = [];
  for (let k = 0; k < 20000; k++) waste.push({ k, r: [k] });
  for (let q = 0; q <= r; q++) {
    const o = parsed[q];
    if (o["r" + q + "_0"] !== 0 || o["r" + q + "_399"] !== 399) lostJson++;
  }
}
console.log("parsed", parsed.length, "lost", lostJson, Object.keys(parsed[7]).length);
