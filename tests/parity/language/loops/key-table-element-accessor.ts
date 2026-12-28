// `o[K[r % 2]] = n` over many objects runs as a raw loop that reads the key
// table only once. A table whose reads run code (an element accessor, own or
// inherited, or a proxy) keeps the ordinary loop: the getter runs on each
// read, may answer another key each time, and may throw.
const boxes = (n = 100, extra = false): any => { const g: any[] = []; for (let i = 0; i < n; i++) g.push(extra && i === 50 ? { a: 0, v: 0, z: 1 } : { a: 0, v: 0, w: 0 }); return g; };
const sum = (g: any): string => { let a = 0, v = 0, w = 0; for (const o of g) { a += Number(o.a); v += Number(o.v); w += Number(o.w ?? 0); } return a + '/' + v + '/' + w + '/' + Object.keys(g[3]).join(''); };
function loop(g: any, K: any): void {
  for (let r = 0; r < 40; r++) {
    for (let j = 0; j < 100; j++) {
      const o = g[j];
      o[K[r % 2]] = r + j;
    }
  }
}
function run(name: string, g: any, make: (count: () => number) => any): void {
  let calls = 0;
  let out = '';
  try { const K = make(() => ++calls); loop(g, K); } catch (e: any) { out = 'throw ' + e.constructor.name; }
  console.log(name, 'calls', calls, sum(g), out);
}
const table = (get: (n: number) => any, index: number, count: () => number): any => {
  const K: any = ['a', 'v'];
  Object.defineProperty(K, index, { get() { return get(count()); }, configurable: true, enumerable: true });
  return K;
};
run('plain', boxes(), () => ['a', 'v']);
run('frozen', boxes(), () => Object.freeze(['a', 'v']));
run('counts 1', boxes(), (c) => table(() => 'v', 1, c));
run('counts 0', boxes(), (c) => table(() => 'a', 0, c));
run('other key', boxes(), (c) => table((n) => n % 3 === 0 ? 'w' : 'v', 1, c));
{ const g = boxes(); run('changes receivers', g, (c) => table((n) => { if (n === 1) g[7] = { v: 0, a: 0, w: 5 }; if (n === 60) Object.freeze(g[9]); return 'v'; }, 1, c)); }
run('mixed shapes', boxes(100, true), (c) => table(() => 'v', 1, c));
run('no such key', boxes(), (c) => table(() => 'nw', 1, c));
run('number key', boxes(), (c) => table(() => 5, 1, c));
{ const s = Symbol('s'); run('symbol key', boxes(), (c) => table(() => s, 1, c)); }
run('throws', boxes(), (c) => table((n) => { if (n === 3) throw new RangeError('x'); return 'v'; }, 1, c));
run('inherited', boxes(), (c) => { const K: any = ['a']; K.length = 2; Object.setPrototypeOf(K, { get 1() { c(); return 'v'; } }); return K; });
run('proxy', boxes(), (c) => new Proxy(['a', 'v'], { get(t: any, k) { if (k === '1') c(); return t[k]; } }));
class T extends Array { get [Symbol.toStringTag]() { return 'T'; } }
run('subclass', boxes(), (c) => { const K: any = new T(); K.push('a', 'v'); Object.defineProperty(K, 1, { get() { c(); return 'v'; } }); return K; });
{ const g = boxes(); run('object key', g, (c) => ['a', { toString() { c(); return 'v'; } }]); }
export {};
