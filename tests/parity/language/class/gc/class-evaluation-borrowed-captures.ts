// parity-env: PERRY_GC_SCHEDULE_SEED=41
// The evaluation a borrowed method names, its captures and its accessor homes
// move while the calls stay warm.
function make(tag: string) {
  const cell = { tag };
  class A {
    #p = { tag };
    m(x: any) { return [cell.tag, x]; }
    get g() { return [cell.tag, (this as any)?.id]; }
    set s(v: any) { (this as any).w = [cell.tag, v]; }
    *gen(x: any) { yield cell.tag; yield [x, cell.tag]; }
    nest() { return new (class { r(o: any) { return o.#p.tag; } })(); }
  }
  class B extends A {
    #m(x: any) { return [cell.tag + "B", x]; }
    get g() { return [super.g[0] + "B", (this as any)?.id]; }
    pm() { return this.#m; }
  }
  return { A, B } as any;
}
let bad = 0;
const check = (ok: boolean) => { if (!ok) bad++; };
for (let round = 0; round < 6; round++) {
  const p = make(`p${round}`), q = make(`q${round}`);
  const a = new p.B(), b = new q.B();
  b.id = `id${round}`;
  for (let i = 0; i < 40; i++) {
    const junk = [{ i }, `${i}`];
    const r = p.A.prototype.m.call(b, junk);
    check(r[0] === `p${round}` && r[1] === junk);
    check(p.A.prototype.m.call(undefined, i)[0] === `p${round}` && b.m(i)[0] === `q${round}`);
    const g = Reflect.get(p.B.prototype, "g", b);
    check(g[0] === `p${round}B` && g[1] === `id${round}` && b.g[0] === `q${round}B`);
    Reflect.set(p.A.prototype, "s", junk, b);
    check(b.w[0] === `p${round}` && b.w[1] === junk);
    check([...p.A.prototype.gen.call(b, i)].join() === `p${round},${i},p${round}`);
    check(a.pm().call(b, junk)[0] === `p${round}B` && a.nest().r(a) === `p${round}`);
    let threw = false;
    try { a.nest().r(b); } catch (e) { threw = e instanceof TypeError; }
    check(threw);
  }
}
console.log("bad", bad);
