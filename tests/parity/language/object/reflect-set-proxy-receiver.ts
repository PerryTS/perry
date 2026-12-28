// Reflect.set with a Proxy receiver defines the key on the Proxy's target
// (10.1.9.2 step 2.e), so the inherited accessor no longer answers for it.
class A { set q(v: any) { console.log("setter", v); } get q() { return "getter"; } }
const o: any = new A();
const p = new Proxy(o, {});
console.log(Reflect.set({}, "q", 5, p));
console.log(Object.hasOwn(o, "q"), p.q);
console.log(o.q);
o.q = 6;
console.log(o.q);
class B { set q(v: any) { console.log("setter", v); } get q() { return "getter"; } }
const n: any = new B();
console.log(Reflect.set({}, "q", 5, new Proxy(new Proxy(n, {}), {})), n.q);
n.q = 6;
console.log(n.q);
export {};
