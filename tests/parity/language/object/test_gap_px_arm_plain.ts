// R-PX-ARM: a Proxy internal method takes one arm (ECMA-262 10.5.x step
// "If trap is undefined, return ? target.[[...]]"). Ordinary targets: what
// the forward would run on the target (a getter, a setter, a store, the
// function itself) must not run beside a trap, and must run without one.
const out: string[] = [];
const recv: any = { tag: "recv" };

// [[Get]]: the target's getter, with the Receiver.
{
  const t: any = { get g() { out.push("getter this=" + (this === recv ? "recv" : this === t ? "target" : "proxy")); return 1; } };
  const trapped: any = new Proxy(t, { get(t: any, k: any, r: any) { return 7; } });
  const plain: any = new Proxy(t, {});
  console.log("get", trapped.g, Reflect.get(trapped, "g", recv), plain.g, Reflect.get(plain, "g", recv), out.join("; "));
  out.length = 0;
}
// [[Set]]: the target keeps its value beside a trap.
{
  const t: any = { a: 0, set s(v: any) { out.push("setter " + v); } };
  const trapped: any = new Proxy(t, { set(t: any, k: any, v: any, r: any) { return true; } });
  trapped.a = 5;
  trapped.s = 6;
  console.log("set trapped", t.a, Object.keys(t).join("+"), out.join("; "));
  const plain: any = new Proxy(t, {});
  plain.a = 8;
  plain.s = 9;
  plain.fresh = 10;
  console.log("set plain", t.a, t.fresh, Object.keys(t).join("+"), out.join("; "));
  out.length = 0;
  const r: any = {};
  console.log("set receiver", Reflect.set(trapped, "a", 11, r), r.a, Reflect.set(plain, "a", 12, r), r.a, t.a);
}
// The design's fixture: a spread of a Proxy of an Array whose `get` trap
// answers every key holds no Array method.
{
  const arr: any[] = [1, 2];
  const px: any = new Proxy(arr, { get(t: any, k: any, r: any) { return 7; } });
  const d: any = { ...px };
  const f = d.x;
  if (typeof f === "function") f.call(arr);
  console.log("spread", JSON.stringify(d), typeof f, typeof d.join, typeof px.join, typeof d[0]);
  const open: any = new Proxy(arr, {});
  const e: any = { ...open };
  console.log("spread plain", JSON.stringify(e), typeof open.join, open.join("-"), open.length);
}
// [[Call]] and [[Construct]] of a function target.
{
  function F(this: any, x: any): any { out.push("F ran new=" + (new.target !== undefined)); if (new.target) { this.x = x; return; } return x + 1; }
  const trapped: any = new Proxy(F, {
    apply(t: any, th: any, args: any) { return "applied " + args.join("+"); },
    construct(t: any, args: any, nt: any) { return { x: "constructed " + args.join("+") }; },
  });
  const plain: any = new Proxy(F, {});
  console.log("call", trapped(1, 2), new trapped(3).x, plain(1), new plain(3).x, Reflect.apply(plain, recv, [4]), out.join("; "));
  out.length = 0;
  const half: any = new Proxy(F, { apply(t: any, th: any, args: any) { return "applied"; } });
  console.log("call half", half(1), new half(5).x, out.join("; "));
  out.length = 0;
}
// has / delete / defineProperty / getOwnPropertyDescriptor / ownKeys on an
// ordinary target, the trap answering for the target.
{
  const t: any = { a: 1, b: 2 };
  const px: any = new Proxy(t, {
    has(t: any, k: any) { return k === "ghost"; },
    deleteProperty(t: any, k: any) { return true; },
    defineProperty(t: any, k: any, d: any) { return true; },
    getOwnPropertyDescriptor(t: any, k: any) { return k === "a" ? { value: "A", configurable: true, enumerable: true, writable: true } : undefined; },
    ownKeys(t: any) { return ["a", "ghost"]; },
  });
  delete px.a;
  Object.defineProperty(px, "c", { value: 3, configurable: true, enumerable: true, writable: true });
  console.log("object ops", "ghost" in px, "b" in px, JSON.stringify(t), JSON.stringify(Object.keys(px)), JSON.stringify(Object.getOwnPropertyDescriptor(px, "a")), JSON.stringify({ ...px }));
  const plain: any = new Proxy(t, {});
  delete plain.a;
  Object.defineProperty(plain, "c", { value: 3, configurable: true, enumerable: true, writable: true });
  console.log("object ops plain", "ghost" in plain, "b" in plain, JSON.stringify(t), JSON.stringify(Object.keys(plain)), JSON.stringify({ ...plain }));
}
// A handler chosen at run time, and a trap that forwards by itself.
{
  const t: any = { get g() { out.push("getter"); return 1; } };
  const pick = Date.now() > 0;
  const h: any = pick ? {} : { get(t: any, k: any, r: any) { return 7; } };
  const px: any = new Proxy(t, h);
  const own: any = new Proxy(t, { get(t: any, k: any, r: any) { return Reflect.get(t, k, r); } });
  console.log("chosen", px.g, own.g, out.join("; "));
}
