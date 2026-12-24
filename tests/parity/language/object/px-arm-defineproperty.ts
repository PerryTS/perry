// R-PX-ARM: a Proxy internal method takes one arm (ECMA-262 10.5.x step
// "If trap is undefined, return ? target.[[...]]"): the `defineProperty` trap, or the
// forward to the target. The target is a Proxy that logs every internal method
// reaching it, so a forward that runs (or one that must not) is in the output.
const log: string[] = [];
const recv: any = { tag: "recv" };
const P1: any = { marker: 1 };
function Other(this: any) {}
function mkBase(): any {
  const o: any = { a: 1 };
  Object.defineProperty(o, "g", { get(this: any) { log.push("base.g this=" + (this === recv ? "recv" : this === o ? "base" : "other")); return 2; }, configurable: true, enumerable: true });
  Object.defineProperty(o, "s", { set(this: any, v: any) { log.push("base.s this=" + (this === recv ? "recv" : this === o ? "base" : "other") + " v=" + v); }, configurable: true, enumerable: true });
  return o;
}
function T(base: any): any {
  return new Proxy(base, {
    get(t: any, k: any, r: any) { log.push("T.get:" + String(k)); return Reflect.get(t, k, r); },
    set(t: any, k: any, v: any, r: any) { log.push("T.set:" + String(k)); return Reflect.set(t, k, v, r); },
    has(t: any, k: any) { log.push("T.has:" + String(k)); return Reflect.has(t, k); },
    deleteProperty(t: any, k: any) { log.push("T.delete:" + String(k)); return Reflect.deleteProperty(t, k); },
    defineProperty(t: any, k: any, d: any) { log.push("T.define:" + String(k)); return Reflect.defineProperty(t, k, d); },
    getOwnPropertyDescriptor(t: any, k: any) { log.push("T.gopd:" + String(k)); return Reflect.getOwnPropertyDescriptor(t, k); },
    ownKeys(t: any) { log.push("T.ownKeys"); return Reflect.ownKeys(t); },
    getPrototypeOf(t: any) { log.push("T.getProto"); return Reflect.getPrototypeOf(t); },
    setPrototypeOf(t: any, v: any) { log.push("T.setProto"); return Reflect.setPrototypeOf(t, v); },
    isExtensible(t: any) { return Reflect.isExtensible(t); },
    preventExtensions(t: any) { log.push("T.preventExt"); return Reflect.preventExtensions(t); },
    apply(t: any, th: any, args: any) { log.push("T.apply"); return Reflect.apply(t, th, args); },
    construct(t: any, args: any, nt: any) { log.push("T.construct"); return Reflect.construct(t, args, nt); },
  });
}
function act(px: any, base: any): string {
  Object.defineProperty(px, "d", { value: 1, configurable: true, writable: true, enumerable: true }); const r = Reflect.defineProperty(px, "e", { value: 2, configurable: true }); return String(r) + "," + String(base.d) + "," + String(base.e);
}
function show(what: string, px: any, base: any): void {
  let r: string;
  try { r = act(px, base); } catch (e: any) { r = "threw " + (e && e.constructor && e.constructor.name); }
  console.log(what + " => " + r + " | " + log.join(" "));
  log.length = 0;
}

// The trap is there: the trap arm alone.
{
  const base = mkBase();
  const px: any = new Proxy(T(base), { defineProperty(t: any, k: any, d: any) { log.push("px.define"); return true; } });
  show("defineProperty trap", px, base);
}
// No trap: the forward.
{
  const base = mkBase();
  const px: any = new Proxy(T(base), {});
  show("defineProperty none", px, base);
}
// The trap removed later.
{
  const base = mkBase();
  const h: any = { defineProperty(t: any, k: any, d: any) { log.push("px.define"); return true; } };
  const px: any = new Proxy(T(base), h);
  show("defineProperty before delete", px, base);
  delete h.defineProperty;
  show("defineProperty after delete", px, base);
}
// The trap set to undefined, then to null.
{
  const base = mkBase();
  const h: any = { defineProperty(t: any, k: any, d: any) { log.push("px.define"); return true; } };
  const px: any = new Proxy(T(base), h);
  h.defineProperty = undefined;
  show("defineProperty undefined", px, base);
  h.defineProperty = null;
  show("defineProperty null", px, base);
}
// The trap added later.
{
  const base = mkBase();
  const h: any = {};
  const px: any = new Proxy(T(base), h);
  show("defineProperty before add", px, base);
  h.defineProperty = function (t: any, k: any, d: any) { log.push("px.define"); return true; };
  show("defineProperty after add", px, base);
}
// A second handler without the trap at the same ProxyCreate.
{
  const hs: any[] = [{ defineProperty(t: any, k: any, d: any) { log.push("px.define"); return true; } }, {}];
  for (const h of hs) {
    const base = mkBase();
    const px: any = new Proxy(T(base), h);
    show("defineProperty one of two", px, base);
  }
}
// The trap inherited, then the handler's prototype replaced.
{
  const base = mkBase();
  const h: any = Object.create({ defineProperty(t: any, k: any, d: any) { log.push("px.define"); return true; } });
  const px: any = new Proxy(T(base), h);
  show("defineProperty inherited", px, base);
  Object.setPrototypeOf(h, {});
  show("defineProperty prototype replaced", px, base);
}
// A Proxy of the Proxy without the trap: its forward reaches the trap.
{
  const base = mkBase();
  const inner: any = new Proxy(T(base), { defineProperty(t: any, k: any, d: any) { log.push("px.define"); return true; } });
  const px: any = new Proxy(inner, {});
  show("defineProperty outer forwards", px, base);
}
