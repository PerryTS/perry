// `Boolean(x)` evaluates `x` once, also when `x` is an integer expression
// with side effects (`Boolean(bytes[p++] & 1)`), and so does `!!x`.
function read(b: Uint8Array): string {
  let p = 0;
  const x = Boolean(b[p++] & 1);
  const y = Boolean((b[p++] >> 1) & 1);
  const z = !!(p++ & 1);
  return [x, y, z, p].join();
}
console.log("const", read(new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8])));

function positions(b: Uint8Array): string {
  let p = 0, hits = 0;
  const a = Boolean(b[p++] & 1), c = Boolean(b[p++] & 2);
  const d = Boolean((b[p++] << 1) & 8);
  if (Boolean(b[p++] & 4)) hits++;
  while (Boolean(b[p++] & 7) && p < 12) hits++;
  const o = { x: Boolean(b[p++] & 1), y: [Boolean(p++ & 1)] };
  const s = `${Boolean(p++ & 1)}`;
  const same = (q: boolean): boolean => q;
  const g = same(Boolean(p++ & 1));
  const t = Boolean(p++ & 1) ? p++ : 0;
  const n = !!!(p++ & 1);
  return [a, c, d, hits, o.x, o.y[0], s, g, t, n, p].join();
}
console.log("positions", positions(new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16])));

class Reader {
  pos = 0;
  b: Uint8Array;
  constructor(b: Uint8Array) { this.b = b; }
  bit(): boolean { return Boolean(this.b[this.pos++] & 1); }
  second(): boolean { const r = !!((this.b[this.pos++] >> 1) & 1); return r; }
}
const r = new Reader(new Uint8Array([1, 2, 3, 4, 5, 6]));
console.log("method", r.bit(), r.pos, r.second(), r.pos, r.bit(), r.pos);

function assign(b: Uint8Array): string {
  let p = 0, ok = false, k = 0;
  const seen: (boolean | number)[] = [];
  ok = Boolean(b[p++] & 1); seen.push(ok, p);
  ok = Boolean(p++ & 1); seen.push(ok, p);
  k = ~b[p++]; seen.push(k, p);
  const e: boolean = ok = Boolean(p++ & 1); seen.push(e, ok, p);
  const l = Boolean(p++ & 1) && Boolean(p++ & 1); seen.push(l, p);
  seen.push(Boolean(p++ & 1) === Boolean(p++ & 1), p);
  seen.push(Boolean(p++ * 2), p, Boolean(p++ - 3), p, Boolean(-p++), p, Boolean(~p++), p);
  return seen.join();
}
console.log("assign", assign(new Uint8Array([1, 2, 3, 200, 5, 6, 7, 255])));

const truth = (n: number): string =>
  [Boolean(n & 1), Boolean(n | 0), Boolean(~n), Boolean(n * 0.5), Boolean(n - n), Boolean(-n), Boolean(n / 0)].join();
console.log("truth", truth(0), truth(1), truth(-1), truth(2.5), truth(NaN), truth(Infinity));
