// parity-env: PERRY_GC_SCHEDULE_SEED=41
// The class objects, their prototypes, the methods and the receivers of two
// evaluations move while super calls and private accesses stay warm.
function make(tag: string) {
  class A { m(x: number) { return { tag, x }; } get g() { return [this]; } }
  class B extends A {
    #v: any = { tag };
    #n = 0;
    #m(x: any) { return { x, v: this.#v }; }
    m(x: number) { const r = super.m(x); return { tag: r.tag + "B", x: r.x }; }
    getter() { return super.g[0] === (this as any); }
    get(o: B) { return o.#v; }
    set(o: B, v: any) { o.#v = v; o.#n++; return o.#n; }
    call(o: B, x: any) { return o.#m(x); }
    has(o: any) { return #v in o && #m in o; }
  }
  return { A, B } as any;
}
let bad = 0;
const check = (ok: boolean) => { if (!ok) bad++; };
const throws = (f: () => unknown) => { try { f(); return false; } catch (e) { return e instanceof TypeError; } };
for (let round = 0; round < 6; round++) {
  const p = make(`p${round}`), q = make(`q${round}`);
  const a = new p.B(), b = new q.B();
  for (let i = 0; i < 60; i++) {
    const junk = [{ i }, `${i}`];
    check(a.m(i).tag === `p${round}B` && b.m(i).tag === `q${round}B` && a.m(i).x === i);
    check(a.getter() && b.getter());
    check(a.set(a, { tag: `s${i}`, junk }) === i + 1 && a.get(a).tag === `s${i}`);
    check(b.set(b, `t${i}`) === i + 1 && b.get(b) === `t${i}`);
    check(a.call(a, junk).x === junk && a.call(a, i).v === a.get(a));
    check(a.has(a) && !a.has(b) && !b.has(a));
    check(throws(() => a.get(b)) && throws(() => b.set(a, 1)) && throws(() => a.call(b, 1)));
  }
  p.A.prototype.m = (x: number) => ({ tag: "new", x });
  check(a.m(1).tag === "newB" && b.m(1).tag === `q${round}B`);
  Object.setPrototypeOf(q.B.prototype, p.A.prototype);
  check(b.m(1).tag === "newB");
}
console.log("bad", bad);
