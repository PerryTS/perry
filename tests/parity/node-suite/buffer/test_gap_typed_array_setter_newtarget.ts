// A view born with another prototype (Reflect.construct's newTarget) runs
// that prototype's setters and traps.
let calls = 0;
const name = ["wat", "ched"].join("");
function F() {}
F.prototype = Object.create(Uint8Array.prototype, {
  watched: { set(this: any, _v: any) { calls++; if (calls === 2) this.buffer.transfer(); } },
});
function G() {}
G.prototype = new Proxy(Object.create(Uint8Array.prototype), {
  set(_t, k, _v, receiver) {
    calls++; console.log("trap", String(k));
    if (calls === 2) receiver.buffer.transfer();
    return true;
  },
});
function loop(view: Uint8Array, k: string) {
  let sum = 0;
  for (let i = 0; i < view.length; i++) { (view as any)[k] = i; sum += view[i] ?? 100; }
  return sum;
}
for (const target of [F, G] as any[]) {
  calls = 0;
  const view = Reflect.construct(Uint8Array, [4], target) as Uint8Array;
  view.set([1, 2, 3, 4]);
  console.log("proto", Object.getPrototypeOf(view) === target.prototype);
  console.log("sum", loop(view, name), calls, view.length);
}
const local = Reflect.construct(Float64Array, [3], F as any) as any;
calls = 0;
local[name] = 7;
console.log("float", calls, Object.hasOwn(local, name));
