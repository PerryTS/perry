// Language cases from legacy-web issues closed when `--target web` moved to the
// web runtime: #15113 #15116 #15133 #15240 #15264 #15821 #15823 #15928 #15929
// #15930 #15960 #15978 #16602 #16603 #15298.
// The program has no import/export, so it compiles as a script (sloppy mode),
// where a refused store does not throw; Reflect.set reports the refusal.
const frozen: any = { a: 1 };
Object.freeze(frozen);
const closed: any = { b: 1 };
Object.preventExtensions(closed);
console.log("15113", Object.isFrozen(frozen), Object.isExtensible(frozen), Reflect.set(frozen, "a", 2), frozen.a,
  Object.isExtensible(closed), Reflect.set(closed, "c", 3), closed.c, Object.isSealed(Object.seal({ x: 1 })));

const gen = { [Symbol.iterator]: function* () { yield 1; yield 2; } };
const manual = { [Symbol.iterator]() { let i = 0; return { next: () => ({ value: i, done: i++ >= 3 }) }; } };
console.log("15116", JSON.stringify(Array.from(gen)), JSON.stringify([...gen]), JSON.stringify(Array.from(manual)));

const order: string[] = [];
const getter = { get m() { order.push("get m"); return (x: number) => x; } };
getter.m((order.push("arg"), 1));
console.log("15133", order.join(","));
try { const n: any = 5; console.log(Math.max(...n)); } catch (e) { console.log("15133 TypeError", e instanceof TypeError); }

const coerced: string[] = [];
const v = (n: string, x: number) => ({ valueOf() { coerced.push(n); return x; } });
console.log("15240", Math.max(v("a", 1) as any, v("b", 3) as any, v("c", 2) as any), Math.min(1, 2, 3, -1), coerced.join(","));

try { const p: any = 5; console.log("k" in p); } catch (e) { console.log("15264 TypeError", e instanceof TypeError); }

function Ctor(this: any, x: number) { this.x = x; }
const holder: any = { f: function g(this: any) { return this === holder; } };
function who(this: any) { return this && this.tag; }
const tagged: any = { tag: "T", who };
const G: any = Ctor;
const inst = new G(3);
console.log("15821", tagged.who(), holder.f(), inst.x, inst instanceof (Ctor as any));

const proxy = new Proxy({ a: 1 } as any, { get: (t, k) => (k in t ? t[k] : "dflt:" + String(k)) });
const revocable = Proxy.revocable({} as any, {});
revocable.revoke();
let revoked = "no throw";
try { revocable.proxy.x; } catch (e) { revoked = "TypeError " + (e instanceof TypeError); }
console.log("15823", proxy.a, proxy.zz, revoked);

class Priv { #x = 1; #m() { return this.#x + 1; } static has(o: any) { return #x in o; } run() { this.#x = 5; return this.#m(); } }
const priv = new Priv();
console.log("15928", priv.run(), Priv.has(priv), Priv.has({}));

const computed = { v: 7, get(this: any) { return this.v; } };
const key = "get";
function* two() { yield 1; yield 2; }
console.log("15929", (computed as any)[key](), (two() as any)[Symbol.iterator]().next().value);

function NewTarget(this: any) { console.log("15930 function", new.target === NewTarget); }
new (NewTarget as any)();
class NA { constructor() { console.log("15930 class", new.target.name); } }
class NB extends NA {}
new NB();
console.log("15930 Reflect.construct", Reflect.construct(NA, [], NB) instanceof NB);

class PP { #x = "p"; px() { return this.#x; } }
class PQ extends PP { #x = "q"; qx() { return this.#x; } }
const pq = new PQ();
console.log("15960", pq.px(), pq.qx());

function make() { return class { #b = 1; static is(o: any) { return #b in o; } }; }
const K1 = make(), K2 = make();
console.log("15978", K1.is(new K1()), K1.is(new K2()), K2.is(new K2()));

const later = new Promise<number>(r => { console.log("16602 executor ran"); setTimeout(() => r(42), 10); });
later.then(v => {
  console.log("16602 then", v);
  (globalThis as any)["Math"] = { max: () => -1 };
  console.log("15298", Math.max(1, 2));
});
async function awaited() { const v = await new Promise<number>(r => r(7)); console.log("16603 await", v); }
awaited();
