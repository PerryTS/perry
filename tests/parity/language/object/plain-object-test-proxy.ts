class C { q: any; constructor(q: any) { this.q = q; } }
function walk(o: any): string { let s = ""; if (o && Object.getPrototypeOf(o) === Object.prototype) { for (const k in o) s += k + "=" + typeof o[k] + ":" + String(o.q) + ";"; } return s; }
// Proxies: no trap, a trap that answers Object.prototype, a trap that answers another
const all: any[] = [new Proxy(new C("p"), {}), new Proxy({ q: 2 }, {}),
  new Proxy(new C("t"), { getPrototypeOf: () => Object.prototype }), new Proxy({ q: 3 }, { getPrototypeOf: () => C.prototype })];
console.log(all.map(walk).join("|"));
