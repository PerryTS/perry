// A call keeps the receiver and the callee it read before an argument yields,
// however the callee is written.
class Base { b(x: any) { return ["base", (this as any).v, x]; } }
class Own extends Base {
  v = 7; #p = 9;
  #m(x: any) { return [this.#p, x]; }
  *priv(): any { return this.#m(yield 1); }
  *optPriv(): any { return this?.#m(yield 1); }
  *sup(): any { return super.b(yield 1); }
  *supKey(): any { return super["b"](yield 1); }
}
const make = (v: any): any => ({ v, m(x: any) { return [this?.v, x]; }, s: "abc", f: undefined });
let o: any = make(5);
const own = new Own();
const cases: Record<string, () => any> = {
  *member() { return o.m(yield 1); },
  *index() { return o["m"](yield 1); },
  *computed() { return o[yield "key"](yield 1); },
  *optionalCall() { return o.m?.(yield 1); },
  *optionalMember() { return o?.m(yield 1); },
  *grouped() { return (o.m)(yield 1); },
  *groupedOptionalCall() { return (o.m)?.(yield 1); },
  *groupedIndex() { return (o["m"])?.(yield 1); },
  *groupedChain() { return (o?.m)(yield 1); },
  *asserted() { return o.m!?.(yield 1); },
  *cast() { return (o.m as any)(yield 1); },
  *missing() { return o.f?.(yield 1); },
  *missingObject() { return o.f?.m(yield 1); },
  *receiver() { return (yield "receiver").m(yield 1); },
  *text() { return o.s?.charAt(yield 1); },
  *textCode() { return [o.s.charCodeAt(yield 1), o.s?.slice(yield 2)]; },
  *both() { return [o.m(yield 1), o.m?.(yield 2)]; },
  priv: () => own.priv(), optPriv: () => own.optPriv(), sup: () => own.sup(), supKey: () => own.supKey(),
};
for (const name in cases) {
  o = make(5);
  const it = cases[name](); const out: any[] = [];
  let r = it.next();
  while (!r.done && out.length < 9) {
    out.push(r.value);
    const send = r.value === "key" ? "m" : r.value === "receiver" ? make("other") : r.value;
    if (r.value === 1) o = make("later");
    r = it.next(send);
  }
  console.log(name, JSON.stringify(out), JSON.stringify(r));
}
