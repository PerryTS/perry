//! `Proxy` on the web target. Expected output is Node's for a module.

use super::run_web_source;

#[test]
fn a_proxied_array_is_an_array() {
    assert_eq!(
        run_web_source(
            r#"
const p: any = new Proxy([1, 2, 3], {});
const q: any = new Proxy(p, {});
function local(): string { const r: any = new Proxy([4], {}); return [Array.isArray(r), r.length, r[0]].join(); }
console.log(Array.isArray(p), Array.isArray(q), Array.isArray(new Proxy({}, {})), local());
console.log(p.length, p[1], p.map((x: number) => x * 2).join(), [...p].join(), q.includes(3));
p.push(4);
console.log(p.length, q[3]);
async function inAsync(): Promise<void> {
  const a: any = new Proxy([5, 6], {});
  const check = (v: any) => Array.isArray(v);
  a.push(7);
  console.log("async", check(a), a.length, a[2]);
}
inAsync();
"#
        ),
        "true true false true,1,4\n3 2 2,4,6 1,2,3 true\n4 4\nasync true 3 7"
    );
}

#[test]
fn a_revoked_proxy_throws() {
    assert_eq!(
        run_web_source(
            r#"
const { proxy, revoke } = Proxy.revocable({ a: 1 } as any, {});
console.log(typeof Proxy, typeof Proxy.revocable, proxy.a);
revoke();
try { console.log(proxy.a); } catch (e: any) { console.log(e instanceof TypeError); }
function local(): void {
  const r: any = Proxy.revocable([] as any, { get: (t: any, k: any) => k === "z" ? "trap" : t[k] });
  console.log(Array.isArray(r.proxy), r.proxy.z, r.proxy.length, typeof r.revoke, Object.keys(r).join());
  console.log(r.revoke(), r.revoke());
  try { console.log(Array.isArray(r.proxy)); } catch (e: any) { console.log(e instanceof TypeError); }
}
local();
async function inAsync(): Promise<void> {
  const r: any = Proxy.revocable({ b: 2 }, {});
  console.log("async", r.proxy.b);
  r.revoke();
  try { console.log(r.proxy.b); } catch (e: any) { console.log(e instanceof TypeError); }
}
inAsync();
"#
        ),
        "function function 1\ntrue\ntrue trap 0 function proxy,revoke\nundefined undefined\ntrue\nasync 2\ntrue"
    );
}

// The program's traps run with the handler as `this` and see the program's keys only; a
// trap added or removed later counts, and one that throws throws from the operation.
#[test]
fn a_proxy_runs_its_handler_traps() {
    assert_eq!(
        run_web_source(
            r#"
const log: string[] = [];
const target: any = { a: 1, m(this: any) { return this === p; } };
const h: any = {
  get(this: any, t: any, k: any, r: any) { log.push("get " + String(k)); return k === "self" ? this === h : k === "rcv" ? r === p : t[k]; },
  set(t: any, k: any, v: any) { log.push("set " + String(k)); t[k] = v; return true; },
  has(t: any, k: any) { log.push("has " + String(k)); return k in t; },
  deleteProperty(t: any, k: any) { log.push("delete " + String(k)); return delete t[k]; },
  ownKeys(t: any) { log.push("ownKeys"); return Object.getOwnPropertyNames(t); },
};
const p: any = new Proxy(target, h);
console.log(p.a, p.self, p.rcv, p.m());
p.b = 5;
console.log(target.b, "b" in p, delete p.b, "b" in target, Object.keys(p).join());
console.log(log.join("|"));
h.get = () => "later";
console.log(p.a);
h.get = undefined;
console.log(p.a);
h.get = () => { throw new Error("trap"); };
try { console.log(p.a); } catch (e: any) { console.log(e.message); }
h.get = 5;
try { console.log(p.a); } catch (e: any) { console.log(e instanceof TypeError); }
h.deleteProperty = () => false;
try { console.log(delete p.a); } catch (e: any) { console.log(e instanceof TypeError); }
for (const bad of [[1, {}], [{}, null]] as any[]) {
  try { new Proxy(bad[0], bad[1]); console.log("made"); } catch (e: any) { console.log(e instanceof TypeError); }
}
const d: any = new Proxy({}, { ownKeys: () => ["k"], getOwnPropertyDescriptor: () => ({ get: () => 9, enumerable: true, configurable: true }) });
console.log(Object.keys(d).join(), (Object.getOwnPropertyDescriptor(d, "k") as any).get());
async function inAsync(): Promise<void> {
  const q: any = new Proxy({ f(this: any) { return this === q; } } as any, { get: (t: any, k: any) => k === "x" ? 1 : t[k], has: () => true });
  q.y = 3;
  console.log("async", q.x, q.f(), q.y, "none" in q, delete q.y, q.y);
}
inAsync();
"#
        ),
        "1 true true true\n5 true true false a,m\nget a|get self|get rcv|get m|set b|has b|delete b|ownKeys\nlater\n1\ntrap\ntrue\ntrue\ntrue\ntrue\nk 9\nasync 1 true 3 true true undefined"
    );
}

// A proxy of a function is a function: it calls, constructs, and serves as a callback.
#[test]
fn a_proxied_function_or_class_calls_and_constructs() {
    assert_eq!(
        run_web_source(
            r#"
class C { static s = 9; z: number; constructor(z: number) { this.z = z; } get() { return this.z; } }
const f: any = new Proxy(function (this: any, x: number) { return (this ? this.k : 0) + x; }, {});
const t: any = new Proxy((x: number) => x + 1, { apply: (fn: any, self: any, args: any[]) => fn(...args) * 10 });
console.log(typeof f, f(1), f.call({ k: 5 }, 1), f.apply({ k: 6 }, [1]), f.bind({ k: 7 })(1), f.length, [1, 2].map(f).join());
console.log(typeof t, t(1), [1, 2].map(t).join());
const o: any = { k: 8, f };
console.log(o.f(1));
const K: any = new Proxy(C, {});
const D: any = new Proxy(C, { construct: (T: any, args: any[]) => new T(args[0] * 2) });
console.log(typeof K, new K(3).get(), new D(3).z, K.s);
const i: any = new Proxy(new C(4), {});
console.log(i.get(), i.z, i instanceof C);
function cls(): any { return C; }
async function inAsync(): Promise<void> {
  const g: any = new Proxy((x: number) => x + 1, {});
  const J: any = new Proxy(cls(), {});
  console.log("async", g(1), new J(2).get());
}
inAsync();
"#
        ),
        "function 1 6 7 8 1 1,2\nfunction 20 20,30\n9\nfunction 3 6 9\n4 4 true\nasync 2 2"
    );
}
