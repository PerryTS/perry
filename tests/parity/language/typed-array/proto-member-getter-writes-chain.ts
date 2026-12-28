// A getter on the typed-array prototype chain that itself writes the chain while
// the method is looked up: it runs once per call, before the arguments, and the
// function it answered is the one called.
const TA: any = Object.getPrototypeOf(Uint8Array.prototype);
const log: string[] = [];
const text = (v: any) => (ArrayBuffer.isView(v) ? Array.from(v as any).join() : String(v));
const arg = (x: any) => { log.push("arg"); return x; };
function round(t: string, P: any, name: string, answer: (old: any) => any, write: (old: any) => void) {
  const old = TA[name];
  const install = () => Object.defineProperty(P, name, { configurable: true, get() { log.push("get"); write(old); return answer(old); } });
  for (const [k, make] of [["u8", () => new Uint8Array([3, 1, 2])], ["f64", () => new Float64Array([3, 1, 2])], ["buf", () => Buffer.from([3, 1, 2])], ["bag", () => Object.assign(new Uint8Array([3, 1, 2]), { e: 1 })]] as [string, () => any][]) {
    const computed = name.slice(0, 1) + name.slice(1);
    const calls: [string, (v: any) => any][] = [
      ["plain", (v) => v[name === "at" ? "at" : name](1)],
      ["named", (v) => (name === "at" ? v.at(1) : v.fill(1, 1))],
      ["object", (v) => (name === "at" ? v.at({ valueOf: () => 1 }) : v.fill({ valueOf: () => 1 }))],
      ["computed", (v) => v[computed](arg(1))],
      ["spread", (v) => v[computed](...arg([1]))],
    ];
    if (name === "fill") calls.push(["ordered", (v) => v.fill(arg(1), 1)]);
    for (const [c, call] of calls) {
      install();
      let r: string;
      try { r = text(call(make())); } catch (e: any) { r = "throws " + e.name; }
      console.log(t, k, c, r, log.splice(0).join());
      if (P !== TA) delete P[name];
      Object.defineProperty(TA, name, { value: old, configurable: true, writable: true });
    }
  }
}
const set = (P: any, name: string, value: any) => Object.defineProperty(P, name, { value, configurable: true, writable: true });
for (const name of ["at", "fill"]) {
  round("own-write", TA, name, () => () => "read", () => set(TA, name, () => "written"));
  round("restores", TA, name, (old) => old, (old) => set(TA, name, old));
  round("replaces, answers built-in", TA, name, (old) => old, () => set(TA, name, () => "written"));
  round("deletes", TA, name, () => TA.indexOf, () => { delete TA[name]; });
  for (const KP of [Uint8Array.prototype, Float64Array.prototype]) {
    round("kind", KP, name, (old) => old, () => set(TA, name, () => "shared written"));
    round("kind undefined", KP, name, () => undefined, () => { delete (KP as any)[name]; });
  }
  round("relinks", TA, name, () => () => "read", () => Object.setPrototypeOf(TA, { x: 1 }));
  Object.setPrototypeOf(TA, Object.prototype);
}
