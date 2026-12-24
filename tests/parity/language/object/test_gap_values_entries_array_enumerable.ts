// Object.values, Object.entries and object spread leave out an element that is
// not enumerable, as Object.keys and Object.assign do.
const show = (n: string, o: any) => { const r = (f: () => any) => { try { return JSON.stringify(f()); } catch (e) { return String(e); } };
  console.log(n, r(() => Object.keys(o)), r(() => Object.values(o)), r(() => Object.entries(o)), r(() => Object.assign({}, o)), r(() => ({ ...o })), r(() => { const k: string[] = []; for (const x in o) k.push(x); return k; })); };
const hide = (o: any, k: any, v?: any) => { Object.defineProperty(o, k, v === undefined ? { enumerable: false } : { value: v, enumerable: false, configurable: true, writable: true }); return o; };
show('dense', hide([0, 1, 2], 1));
show('dense add', hide([0, 1, 2], 3, 'x'));
show('dense strings', hide(['a', 'b'], 0));
{ const a: any = [0, 1, 2]; Object.defineProperty(a, 0, { get: () => 'g', enumerable: false, configurable: true }); Object.defineProperty(a, 2, { get: () => 'h', enumerable: true, configurable: true }); show('getters', a); }
{ const a: any = [0, 1, 2, 3]; Object.defineProperty(a, 0, { get() { Object.defineProperty(a, 2, { enumerable: false }); delete a[3]; return 'g'; }, enumerable: true, configurable: true }); console.log('changing', JSON.stringify(Object.values(a)), JSON.stringify(Object.keys(a))); }
{ const a: any = [0, 1, 2]; Object.defineProperty(a, 0, { get() { Object.defineProperty(a, 'z', { enumerable: false }); return 'g'; }, enumerable: true, configurable: true }); a.z = 1; console.log('changing name', JSON.stringify(Object.entries(a))); }
{ const a: any = new Array(1_100_000); a[1_090_000] = 'far'; a[1_080_000] = 'seen'; hide(a, 1_090_000); a[0] = 0; hide(a, 1, 'n'); show('far', Object.assign(a)); }
{ const a: any = [1, 2]; a.x = 1; a.y = 2; hide(a, 'x'); show('named', a); }
show('frozen', Object.freeze(hide([0, 1, 2], 1)));
{ class A extends Array {} const a: any = new A(); a.push(1, 2, 3); hide(a, 1); show('subclass', a); }
show('exec', /b/.exec('abc'));
{ const f = function (..._: any[]) { return arguments; }; show('arguments', hide((f as any)(1, 2, 3), 1)); const g = function (a: any, b: any) { hide(arguments, 0); return arguments; }; show('mapped', g(1, 2)); }
show('string', hide(new String('abc'), 'x', 1)); show('string2', Object.assign(new String('ab'), { y: 1 })); show('prim', 'ab');
{ const t: any = new Uint8Array([1, 2]); t.p = 1; hide(t, 'q', 2); show('typed', t); console.log('buffer', JSON.stringify(Object.entries(hide(Buffer.from('ab'), 'q', 1)))); }
show('proxy', new Proxy(hide([0, 1, 2], 1), {}));
{ const a: any = JSON.parse('[1,2,3]'); show('json', hide(a, 1)); }
{ const a: any = [0, 1, 2]; Object.defineProperties(a, { 0: { enumerable: false }, 2: { enumerable: false } }); show('defineProperties', a); }
console.log(Object.fromEntries(Object.entries(hide([0, 1, 2], 1))));
{ const { 0: first, ...rest } = hide([0, 1, 2, 3], 1) as any; console.log('rest', first, JSON.stringify(rest)); }
{ const a: any = [0, 1, 2]; Object.defineProperty(a, 0, { get() { Object.defineProperty(a, 1, { enumerable: false }); return 'g'; }, enumerable: true, configurable: true }); console.log('changing spread', JSON.stringify({ ...a })); }
{ const a: any = [0, 1, 2]; Object.defineProperty(a, 1, { writable: false }); show('read-only', a); hide(a, 1); Object.defineProperty(a, 1, { enumerable: true }); show('shown again', a); }
{ const big: any[] = []; for (let i = 0; i < 150_000; i++) big.push(i); hide(big, 140_000); console.log('big', Object.keys(big).length, Object.values(big).length, Object.entries(big).length, Object.keys({ ...big }).length); }
