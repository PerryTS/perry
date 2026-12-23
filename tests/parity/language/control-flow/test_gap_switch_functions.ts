// A function declared in a `switch` exists from the moment the `switch` is entered, for every case.
const t = (name: string, f: (n: number) => any) => { const r: string[] = []; for (let n = 0; n < 4; n++) { try { r.push(JSON.stringify(f(n)) ?? "undefined"); } catch (e) { r.push((e as Error).name + " " + (e as Error).message); } } console.log(name, "|", r.join(" / ")); };
const p = (f: () => any) => { try { return f(); } catch (e) { return (e as Error).name + " " + (e as Error).message; } };
t("called from a later case", (n) => { switch (n) { case 0: function g() { return 5; } case 1: return g(); } return "none"; });
t("captures a parameter", (n) => { switch (n) { case 0: function g() { return n * 10; } case 1: case 2: return g(); } return "none"; });
t("called from an earlier case", (n) => { switch (n) { case 0: return g(); case 1: function g() { return n + 7; } } return "none"; });
t("in the default case", (n) => { switch (n) { case 0: return g(1); default: function g(a: number) { return a + n; } case 2: return g(2); } });
t("in a case test", (n) => { switch (n) { case g(): return "one"; case 0: function g() { return 1; } } return "none"; });
t("same name twice", (n) => { switch (n) { case 0: function g() { return "first"; } return g(); case 1: function h() { return g(); } return h(); } return "none"; });
t("captures a later let", (n) => { switch (n) { case 0: function g() { return x; } case 1: const early = p(g); let x = n; x += 1; return [early, g()]; } return "none"; });
t("let of a skipped case", (n) => { switch (n) { case 0: let x = n; case 1: function g() { return x; } return p(g); } return "none"; });
t("writes a let", (n) => { switch (n) { case 0: function g() { x++; return x; } case 1: let x = n * 5; g(); g(); return x; } return "none"; });
t("shadows a parameter", (n) => { const f = (g: any) => { switch (n) { case 0: function g() { return "inner"; } case 1: return [typeof g, p(() => g())]; } return typeof g; }; return f(3); });
t("not visible outside", (n) => { switch (n) { case 0: function onlyInside() { return 1; } } return typeof (globalThis as any).onlyInside; });
t("recursion", (n) => { switch (n) { case 0: function f(k: number): number { return k < 2 ? 1 : k * f(k - 1); } default: return f(n + 3); } });
t("mutual recursion", (n) => { switch (n) { case 0: function even(k: number): boolean { return k === 0 || odd(k - 1); } case 1: function odd(k: number): boolean { return k !== 0 && even(k - 1); } default: return [even(n), odd(n)]; } });
t("two switches", (n) => { let r = ""; switch (n) { case 0: function g() { return "a"; } default: r += g(); } switch (n) { case 0: function g() { return "b"; } default: r += g(); } return r; });
t("nested switch", (n) => { switch (n % 2) { case 0: function g() { return "outer" + n; } case 1: switch (n) { case 0: function g() { return "inner" + n; } case 3: return g(); } return g(); } });
t("in a loop", (n) => { const r: any[] = []; for (let i = 0; i < 3; i++) switch (i ? 1 : 0) { case 0: function g() { return [i, x]; } case 1: let x = i * 10 + n; r.push(g); } return r.map((g) => g()); });
t("identity per turn", (n) => { const r: any[] = []; for (let i = 0; i < 2; i++) switch (i) { case 0: function g() {} default: r.push(g); } return [r.length, r[0] === r[1]]; });
t("next to a class", (n) => { switch (n) { case 0: function g() { return new C().v; } case 1: class C { v = [n]; } return [g(), p(() => new C().v)]; } return "none"; });
t("class not declared yet", (n) => { switch (n) { case 0: function g() { return C; } case 1: const r = p(g); class C { v = n; } return [r, g() === C, new C().v]; } return "none"; });
t("class uses the function", (n) => { switch (n) { case 0: function g() { return n; } case 1: class C { m() { return g(); } } return new C().m(); } return "none"; });
t("assigned", (n) => { switch (n) { case 0: (g as any) = () => "new"; case 1: function g() { return "old"; } return g(); } return "none"; });
t("closure made earlier", (n) => { switch (n) { case 0: const f = () => g(); return f(); case 1: function g() { return "g" + n; } } return "none"; });
t("arguments and defaults", (n) => { switch (n) { case 0: function g(a = n, ...rest: number[]) { return [a, rest.length, arguments.length]; } default: return [g(), g(1, 2, 3)]; } });
t("the discriminant first", (n) => { const r: string[] = []; const d = () => { r.push("d"); return n; }; switch (d()) { case (r.push("test"), 9): function g() { return "g"; } default: r.push(g()); } return r; });
t("labeled", (n) => { out: switch (n) { case 0: function g() { return "x"; } break out; case 1: return g(); } return "end"; });
t("generator", (n) => { switch (n) { case 0: function* g(): any { yield n; yield n + 1; } case 1: return [...g()]; case 2: return [...h()]; case 3: function* h(): any { yield "h"; } return [...h()]; } });
t("in a generator", (n) => { function* o(): any { switch (n) { case 0: function g() { return n; } yield "zero"; case 1: yield g(); let x = 3; yield (() => g() + x)(); } } return [...o()]; });
switch (1 as number) { case 0: function top() { return y; } case 1: let y = 4; console.log("module", top(), y); }
for (let i = 0; i < 2; i++) switch (i) { case 0: function topLoop() { return i; } default: console.log("module loop", topLoop()); }
(async () => {
  for (let n = 0; n < 3; n++) {
    switch (n) { case 0: async function a() { await null; return z; } case 1: let z = n + 1; console.log("async", await a()); }
    switch (n) { case 0: async function* ag(): any { yield n; await null; yield "e"; } default: const r: any[] = []; for await (const v of ag()) r.push(v); console.log("async generator", r.join()); }
  }
})();
export {};
