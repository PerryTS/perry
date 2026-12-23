// A store to a `let` or `const` before its declaration has run throws, from a
// closure and from a `switch` that entered at a later case.
const t = (n: string, f: () => any) => { try { console.log(n, JSON.stringify(f())); } catch (e: any) { console.log(n, e.name + ": " + e.message); } };
t("closure store", () => { const f = () => { y = 1; }; f(); let y: any; return y; });
t("closure store rhs first", () => { const log: any[] = []; const f = () => { y = (log.push("rhs"), 1); }; try { f(); } catch (e: any) { log.push(e.name); } let y: any = 5; f(); return [log, y]; });
t("closure compound", () => { const f = () => { y += 1; }; f(); let y = 1; return y; });
t("closure update", () => { const f = () => { y++; }; f(); let y = 1; return y; });
t("closure destructure", () => { const f = () => { [y] = [1]; }; f(); let y: any; return y; });
t("closure obj destructure", () => { const f = () => { ({ y } = { y: 1 }); }; f(); let y: any; return y; });
t("closure for of", () => { const f = () => { for (y of [1]); }; f(); let y: any; return y; });
t("closure logical", () => { const f = () => { y ??= 1; }; f(); let y: any; return y; });
t("closure const", () => { const f = () => { (y as any) = 1; }; f(); const y = 1; return y; });
t("function store", () => { g(); let y: any; function g() { y = 1; } return y; });
t("method store", () => { const o = { m() { y = 1; } }; o.m(); let y: any; return y; });
t("nested closure", () => { const f = () => () => { y = 1; }; f()(); let y: any; return y; });
t("after", () => { const f = () => { y = 1; }; let y: any; f(); return y; });
t("after class", () => { const f = () => { C2 = 1 as any; }; let C2: any = class {}; f(); return C2; });
t("loop", () => { const r: any[] = []; for (let i = 0; i < 2; i++) { const f = () => { y = i; }; if (i === 1) { try { f(); } catch (e: any) { r.push(e.name); } } let y: any = 9; f(); r.push(y); } return r; });
const sw = (v: number, store: boolean) => { switch (v) { case 0: let y: any; break; case 1: if (store) y = 1; return y; } };
t("switch read", () => sw(1, false)); t("switch store", () => sw(1, true));
t("switch closure", () => { const s = (v: number) => { switch (v) { case 0: let y: any = 1; break; case 1: const f = () => { y = 2; return y; }; return f(); } }; return s(1); });
t("switch closure read", () => { const s = (v: number) => { switch (v) { case 0: let y: any = 1; break; case 1: const f = () => y; return f(); } }; return s(1); });
t("switch typeof", () => { const s = (v: number) => { switch (v) { case 0: let y: any = 1; break; case 1: return typeof y; } }; return s(1); });
t("switch fallthrough", () => { const s = (v: number) => { switch (v) { case 0: let y: any = 1; case 1: y = 2; return y; } }; return [s(0)]; });
t("switch const", () => { const s = (v: number) => { switch (v) { case 0: const y = 1; default: return y; } }; return [s(0), s(1)]; });
t("switch update", () => { const s = (v: number) => { switch (v) { case 0: let y = 1; default: y++; return y; } }; return [s(0), s(1)]; });
t("switch loop", () => { const r: any[] = []; for (const v of [0, 1]) { switch (v) { case 0: let y: any = 7; break; case 1: try { r.push(y); } catch (e: any) { r.push(e.name); } } } return r; });
t("const after", () => { const f = () => { (y as any) = 1; }; const y: any = 5; f(); return y; });
t("const hoisted fn", () => { const y: any = 5; g(); return y; function g() { (y as any) = 1; } });
t("const switch", () => { const s = (v: number) => { switch (v) { case 0: const y: any = 1; default: (y as any) = 2; return y; } }; return s(0); });
t("const switch skip", () => { const s = (v: number) => { switch (v) { case 0: const y: any = 1; default: (y as any) = 2; return y; } }; return s(1); });
t("const plain", () => { const y: any = 5; const f = () => { (y as any) = 1; }; f(); return y; });
t("const for of", () => { const f = () => { for (y of [1]); }; f(); const y = 1; return y; });
t("const for of after", () => { const f = () => { for (y of [1]); }; const y = 1; f(); return y; });
t("const destructure after", () => { const f = () => { [(y as any)] = [2]; }; const y: any = 1; f(); return y; });
t("value survives", () => { const f = (s: string) => { y = { s: s + "!", a: [s] }; return y; }; let y: any; const r: any[] = []; for (let i = 0; i < 3; i++) r.push(f("v" + i)); return r; });
t("numbers", () => { const add = (n: number) => { total = total + n; }; let total = 0; for (let i = 0; i < 1000; i++) add(i); return total; });
t("hoisted named first", () => { const q: any[] = []; const call = () => put(1); try { call(); } catch (e: any) { q.push(e.name); } let y: any = 0; call(); return [q, y]; function put(v: any) { y = v; } });
t("hoisted after", () => { let y: any = 0; put(3); return y; function put(v: any) { y = v; } });
class Holder { set(v: any): any { let kept: any; const put = (x: any) => { kept = x; }; put(v); return kept; } }
console.log("method", new Holder().set(4));
(async () => {
  const early = async () => { y = await 1; };
  const first = await early().catch((e: any) => e.message);
  let y: any = 0;
  await early();
  console.log("async", first, y);
  function* gen(): any { z = yield 1; }
  const it = gen(); it.next();
  try { it.next(5); } catch (e: any) { console.log("generator", e.message); }
  let z: any = 0;
  const it2 = gen(); it2.next(); it2.next(6);
  console.log("generator", z);
  // A class member captures the binding too, in a loop that suspends.
  const early2: any[] = [];
  for (let q = 0; q < 2; q++) {
    const f = () => { c = 5; };
    try { if (q) f(); } catch (e: any) { early2.push(e.name); }
    await 1;
    let c: any = 0;
    class K { m() { c = 1; return c; } get() { return c; } }
    f(); early2.push(new K().get(), new K().m(), c);
  }
  console.log("async class", early2.join());
  function* loop(): any {
    for (let q = 0; q < 2; q++) {
      const f = () => { c = 5; }, g = () => { c += 2; return c; };
      try { if (q) f(); } catch (e: any) { yield e.name; }
      try { if (q) g(); } catch (e: any) { yield e.name; }
      yield q;
      let c: any = 0;
      class K { m() { c = 1; return c; } get() { return c; } }
      f(); yield new K().get(); yield new K().m(); yield g();
    }
  }
  console.log("generator class", [...loop()].join());
})();
{
  const f = () => { b = 1; };
  try { f(); } catch (e: any) { console.log("module block", e.message); }
  let b: any = 0;
  f();
  console.log("module block", b);
}
