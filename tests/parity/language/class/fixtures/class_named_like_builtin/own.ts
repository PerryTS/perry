export class Set {
  items: number[] = [];
  constructor(xs: number[] = []) { for (const x of xs) this.add(x); }
  add(x: number) { if (!this.items.includes(x)) this.items.push(x); return this; }
  has(x: number) { return this.items.includes(x); }
  delete(x: number) { const i = this.items.indexOf(x); if (i >= 0) this.items.splice(i, 1); return "own" + i; }
  forEach(f: (x: number) => void) { for (const x of this.items) f(x + 100); }
  get size() { return this.items.length + 1000; }
  onlyOwn(x: number) { return "onlyOwn" + x; }
}
export class Map<K, V> {
  k: K[] = []; v: V[] = [];
  get(x: K) { return "own:" + this.v[this.k.indexOf(x)]; }
  set(x: K, y: V) { this.k.push(x); this.v.push(y); return this; }
  has(x: K) { return this.k.includes(x); }
  delete(x: K) { return "own" + this.k.indexOf(x); }
  forEach(f: (v: V, k: K) => void) { this.v.forEach((y, i) => f(y, this.k[i])); }
  get size() { return this.k.length + 1000; }
  onlyOwn(x: number) { return "onlyOwn" + x; }
}
