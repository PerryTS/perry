// The reads of known-reads-of-a-written-prototype.ts when the prototype is
// changed by something else than a store: delete, a redefinition, a computed
// key, a copy, another prototype, a constructor function's new prototype.
// Each class has its own read, so that no other class takes part in it.
const show = (...v: any[]) => console.log(...v.map(String));
const steps = (read: () => void, ...change: (() => void)[]) => {
  read();
  for (const c of change) { try { c(); } catch (e: any) { show(e.name); } read(); }
};

class Del { a = 1; }
(Del.prototype as any).k = 26;
const dels: any[] = [new Del(), new Del()];
steps(() => { for (let i = 0; i < 2; i++) { const o = dels[i]; show("delete", o.k, o.u); } }, () => { delete (Del.prototype as any).k; });

class Def { a = 1; }
(Def.prototype as any).k = 26;
let n = 0;
const defs: any[] = [new Def(), new Def()];
steps(
  () => { for (let i = 0; i < 2; i++) { const o = defs[i]; show("define", o.k, o.u); } },
  () => { Object.defineProperty(Def.prototype, "k", { get() { return ++n; }, configurable: true }); },
  () => { Object.defineProperty(Def.prototype, "u", { value: 8, configurable: true }); },
);

class Comp { a = 1; }
(Comp.prototype as any).k = 26;
const comps: any[] = [new Comp(), new Comp()];
steps(() => { for (let i = 0; i < 2; i++) { const o = comps[i]; show("computed", o.k, o.u); } }, () => { for (const k of ["k", "u"]) (Comp.prototype as any)[k] = 3; });

class Copy { a = 1; }
(Copy.prototype as any).k = 26;
const copies: any[] = [new Copy(), new Copy()];
steps(
  () => { for (let i = 0; i < 2; i++) { const o = copies[i]; show("assign", o.k, o.u); } },
  () => { Object.assign(Copy.prototype, { k: 1, u: 2 }); },
  () => { Reflect.set(copies[1], "u", 3); },
);

class Link { a = 1; }
(Link.prototype as any).k = 26;
const links: any[] = [new Link(), new Link()];
steps(
  () => { for (let i = 0; i < 2; i++) { const o = links[i]; show("link", o.k, o.u); } },
  () => { Object.setPrototypeOf(links[1], { k: 1, u: 2 }); },
  () => { Object.setPrototypeOf(Link.prototype, { u: 9 }); },
);

class Ice { a = 1; }
Object.freeze(Ice.prototype);
const ices: any[] = [new Ice(), new Ice()];
steps(() => { for (let i = 0; i < 2; i++) { const o = ices[i]; show("frozen", o.k, o.u); } }, () => { (Ice.prototype as any).k = 26; });

function Fn(this: any) { this.a = 1; }
(Fn as any).prototype.k = 26;
const fns: any[] = [new (Fn as any)()];
(Fn as any).prototype = { k: 3, u: 4 };
fns.push(new (Fn as any)());
for (let i = 0; i < 2; i++) { const o = fns[i]; show("function", o.k, o.u); }

// A getter on the prototype between the instance and the one with the value.
class Far { a = 1; }
class Mid extends Far { b = 1; }
class Near extends Mid { c = 1; }
(Far.prototype as any).k = 26;
Object.defineProperty(Mid.prototype, "k", { get() { return "getter " + this.a; }, configurable: true });
Object.defineProperty(Mid.prototype, "u", { get() { return "getter " + this.b; }, configurable: true });
const nears: any[] = [new Near(), new Near()];
steps(
  () => { for (let i = 0; i < 2; i++) { const o = nears[i]; show("between", o.k, o.u); } },
  () => { delete (Mid.prototype as any).k; },
);

// An own property without a value: it is `undefined` and hides the 26.
class Bare { a = 1; }
(Bare.prototype as any).k = 26;
const bares: any[] = [new Bare(), new Bare()];
steps(
  () => { for (let i = 0; i < 2; i++) { const o = bares[i]; show("no value", o.k, o.u); } },
  () => { Object.defineProperty(bares[1], "k", { configurable: true }); },
  () => { delete bares[1].k; },
);
