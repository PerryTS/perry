// `a[i] = v` stores into the array `a` held before `i` and `v` ran. When they
// assign `a`, the variable keeps what it was assigned; when they grow the
// array instead, the variable still has the grown array.
type Row = (a: any) => any[];
const show = (x: any): string => {
  if (!Array.isArray(x)) return String(x);
  const keys = Object.keys(x);
  return x.length + "[" + keys.slice(0, 5).concat(keys.slice(5).slice(-3)).map((k) => k + ":" + (typeof x[k as any] === "object" ? JSON.stringify(x[k as any]) : String(x[k as any]))).join() + "]";
};
const line = (name: string, f: () => any[]) => {
  try { console.log(name, "|", f().map(show).join(" | ")); } catch (e) { console.log(name, "|", (e as Error).name); }
};

// Parameters without a type of their own.
const params: Record<string, Row> = {
  value: (a) => { const b = a; a[60] = (a = [9, 8, 7], 5); return [b, a]; },
  atLength: (a) => { const b = a; a[b.length] = (a = [9, 8, 7], 5); return [b, a]; },
  inside: (a) => { const b = a; a[0] = (a = [9, 8, 7], 5); return [b, a]; },
  result: (a) => { const b = a; const r = a[60] = (a = [9, 8, 7], 5); return [b, a, r]; },
  index: (a) => { const b = a; a[(a = [9, 8, 7], 50)] = 6; return [b, a]; },
  indexAtLength: (a) => { const b = a; a[(a = [9, 8, 7], b.length)] = 6; return [b, a]; },
  indexText: (a) => { const b = a; a[(a = [9, 8, 7], "50") as any] = 6; return [b, a]; },
  both: (a) => { const b = a; a[(a = [9, 8, 7], 50)] = (a = [6], 7); return [b, a]; },
  text: (a) => { const b = a; a[60] = (a = [9, 8, 7], "text " + b.length); return [b, a]; },
  object: (a) => { const b = a; a[60] = (a = [9, 8, 7], { k: 1 }); return [b, a]; },
  itself: (a) => { const b = a; a[60] = (a = [9, 8, 7]); return [b, a]; },
  missing: (a) => { const b = a; a[60] = (a = [9, 8, 7], undefined); return [b, a]; },
  nothing: (a) => { const b = a; a[60] = (a = null, 5); return [b, a]; },
  sometimes: (a) => { const b = a; a[60] = b.length < 9 ? (a = [9, 8, 7], 5) : 6; return [b, a]; },
  back: (a) => { const b = a; a[60] = (a = [9, 8, 7], a = b, 5); return [b, a, a === b]; },
  nested: (a) => { const b = a; a[60] = (a[61] = (a = [9, 8, 7], 5)); return [b, a]; },
  chained: (a) => { const b = a; a[60] = a[61] = (a = [9, 8, 7], 5); return [b, a]; },
  called: (a) => { const b = a; const f = () => { a = [9, 8, 7]; return 5; }; a[60] = f(); return [b, a]; },
  calledIndex: (a) => { const b = a; const f = () => { a = [9, 8, 7]; return 60; }; a[f()] = 5; return [b, a]; },
  converted: (a) => { const b = a; a[60] = +({ valueOf: () => { a = [9, 8, 7]; return 4; } } as any); return [b, a]; },
  getter: (a) => { const b = a; const o = { get p() { a = [9, 8, 7]; return 4; } }; a[60] = o.p; return [b, a]; },
  added: (a) => { const b = a; a[60] += (a = [9, 8, 7], 5); return [b, a]; },
  fraction: (a) => { const b = a; a[1.5] = (a = [9, 8, 7], 5); return [b, a]; },
  negative: (a) => { const b = a; a[-1] = (a = [9, 8, 7], 5); return [b, a]; },
  far: (a) => { const b = a; a[200000] = (a = [9, 8, 7], 5); return [b, a]; },
  loop: (a) => { const b = a; for (let i = 0; i < 30; i++) a[a.length] = (i === 20 ? (a = [9, 8, 7]) : 0, i); return [b, a]; },
  loopFrom0: (a) => { const b = a; for (let i = 0; i < 30; i++) a[i] = (i === 20 ? (a = [9, 8, 7]) : 0, i); return [b, a]; },
  loopOften: (a) => { const b = a; for (let i = 0; i < 9; i++) a[a.length] = (i % 3 === 2 ? (a = [i]) : 0, i); return [b, a]; },
  or: (a) => { const b = a; a[60] = (a ||= [9, 8, 7]).length; return [b, a]; },
  and: (a) => { const b = a; a[60] = (a &&= [9, 8, 7]).length; return [b, a]; },
  andIndex: (a) => { const b = a; a[(a &&= [9, 8, 7]).length + 50] = 5; return [b, a]; },
  nullish: (a) => { const b = a; a[60] = (a ??= [9, 8, 7]).length; return [b, a]; },
  arrayPattern: (a) => { const b = a; a[60] = ([a] = [[9, 8, 7]]).length; return [b, a]; },
  arrayPatternIndex: (a) => { const b = a; a[([, ...a] = [0, 9, 8, 7]).length + 50] = 5; return [b, a]; },
  arrayPatternDefault: (a) => { const b = a; a[60] = ([a = [9, 8, 7]] = [] as any[]).length; return [b, a]; },
  objectPattern: (a) => { const b = a; a[60] = (({ a } = { a: [9, 8, 7] }), 5); return [b, a]; },
  objectPatternIndex: (a) => { const b = a; a[({ p: a } = { p: [9, 8, 7] }).p.length + 50] = 5; return [b, a]; },
  addedText: (a) => { const b = a; a[60] = (a += ""); return [b, a]; },
  addedTextIndex: (a) => { const b = a; a[(a += "").length + 50] = 5; return [b, a]; },
  counted: (a) => { const b = a; a[60] = a++; return [b, a]; },
  nestedAtLength: (a) => { const b = a; a[60] = (a[a.length] = (a = [9, 8, 7], 5)); return [b, a]; },
  push: (a) => { const b = a; a[60] = a.push(1); return [b, a, a === b]; },
  pushIndex: (a) => { const b = a; a[a.push(9) + 50] = 4; return [b, a, a === b]; },
  pushLoop: (a) => { const b = a; for (let i = 0; i < 200; i++) a[i] = (a.push(1), 5); return [b, a, a === b]; },
  pushAppend: (a) => { const b = a; for (let i = 0; i < 200; i++) a[a.length] = (a.push(1), 5); return [b, a, a === b]; },
  pushCalled: (a) => { const b = a; const f = () => a.push(1); for (let i = 0; i < 200; i++) a[a.length] = f(); return [b, a, a === b]; },
};
for (const name of Object.keys(params)) {
  line(name, () => params[name]([3, 1, 2]));
  line(name + ", empty", () => params[name]([]));
  line(name + ", sized", () => params[name](new Array(5)));
  line(name + ", strings", () => params[name](["p", "q"]));
}

// Number arrays, each function with an array of its own.
const numbers: Record<string, (a: number[]) => any[]> = {
  called: (a) => { const b = a; const f = () => { a = [9, 8, 7]; return 5; }; a[60] = f(); return [b, a]; },
  calledIndex: (a) => { const b = a; const f = () => { a = [9, 8, 7]; return 60; }; a[f()] = 5; return [b, a]; },
  converted: (a) => { const b = a; a[60] = +({ valueOf: () => { a = [9, 8, 7]; return 4; } } as any); return [b, a]; },
  getter: (a) => { const b = a; const o = { get p() { a = [9, 8, 7]; return 4; } }; a[60] = o.p; return [b, a]; },
  captured: (a) => { const b = a; const get = () => a; a[60] = (a = [9, 8, 7], 5); return [b, get()]; },
  inner: (a) => { const b = a; const run = () => { a[60] = (a = [9, 8, 7], 5); }; run(); return [b, a]; },
  loop: (a) => { const b = a; const f = () => { a = [0]; return 7; }; for (let i = 0; i < 30; i++) a[a.length] = i === 20 ? f() : i; return [b, a]; },
  pushed: (a) => { const b = a; const f = () => a.push(1); for (let i = 0; i < 200; i++) a[a.length] = f(); return [b, a, a === b]; },
};
line("numbers called", () => numbers.called([3, 1, 2]));
line("numbers called index", () => numbers.calledIndex([3, 1, 2]));
line("numbers converted", () => numbers.converted([3, 1, 2]));
line("numbers getter", () => numbers.getter([3, 1, 2]));
line("numbers captured", () => numbers.captured([3, 1, 2]));
line("numbers inner", () => numbers.inner([3, 1, 2]));
line("numbers loop", () => numbers.loop([3, 1, 2]));
line("numbers pushed", () => numbers.pushed([3, 1, 2]));
let m: number[] = [3, 1, 2]; const m0 = m;
const setM = () => { m = [9, 8, 7]; return 5; };
function storeM() { m[60] = setM(); return [m0, m]; }
let n: number[] = [3, 1, 2]; const n0 = n;
const o = { get p() { n = [9, 8, 7]; return 4; } };
function storeN() { n[60] = o.p; return [n0, n]; }
let q: number[] = []; const q0 = q;
const setQ = (i: number) => { if (i === 20) q = [0]; return i; };
function storeQ() { for (let i = 0; i < 30; i++) q[q.length] = setQ(i); return [q0, q]; }
line("module called", storeM); line("module getter", storeN); line("module called in a loop", storeQ);

// Locals, captured variables, module variables, fields.
line("local", () => { let a = JSON.parse("[3,1,2]"); const b = a; a[60] = (a = [9, 8, 7], 5); return [b, a]; });
line("typed", () => { let a: number[] = [3, 1, 2]; const b = a; a[60] = (a = [9, 8, 7], 5); return [b, a]; });
line("captured", () => { let a: number[] = [3, 1, 2]; const b = a; const get = () => a; a[60] = (a = [9, 8, 7], 5); return [b, get()]; });
line("in a closure", () => { let a: number[] = [3, 1, 2]; const b = a; const run = () => { a[60] = (a = [9, 8, 7], 5); }; run(); return [b, a]; });
line("captured and", () => { let a: any = [3, 1, 2]; const b = a; const get = () => a; a[60] = (a &&= [9, 8, 7]).length; return [b, get()]; });
line("captured pattern", () => { let a: any = [3, 1, 2]; const b = a; const get = () => a; a[60] = (({ a } = { a: [9, 8, 7] }), 5); return [b, get()]; });
line("captured text", () => { let a: any = [3, 1, 2]; const b = a; const get = () => a; a[60] = (a += ""); return [b, get()]; });
line("captured nested", () => { let a: any = [3, 1, 2]; const b = a; const get = () => a; a[60] = (a[61] = (a = [9, 8, 7], 5)); return [b, get()]; });
let g: number[] = [3, 1, 2];
const setG = (x: number[]) => { g = x; return 5; };
line("module", () => { const b = g; g[60] = setG([9, 8, 7]); return [b, g]; });
line("module index", () => { const b = g; g[setG([6, 6]) + 60] = 4; return [b, g]; });
line("module value", () => { const b = g; g[60] = (g = [1], 5); return [b, g]; });
line("module and", () => { const b = g; g[60] = (g &&= [9, 8, 7]).length; return [b, g]; });
line("module pattern", () => { const b = g; g[60] = ([g] = [[9, 8, 7]]).length; return [b, g]; });
line("module pattern index", () => { const b = g; g[({ p: g } = { p: [6, 6] }).p.length + 60] = 5; return [b, g]; });
line("module nested", () => { const b = g; g[60] = (g[61] = (g = [9, 8, 7], 5)); return [b, g]; });
line("module loop", () => { const b = g; for (let i = 0; i < 30; i++) g[g.length] = i === 20 ? setG([0]) : i; return [b, g]; });
line("module grows", () => { const b = g; for (let i = 0; i < 200; i++) g[g.length] = g.push(i); return [b, g, g === b]; });
class Box { a: number[] = [3, 1, 2]; run() { const b = this.a; this.a[60] = (this.a = [9, 8, 7], 5); return [b, this.a]; } }
line("field", () => new Box().run());

// The index or the value suspends the function.
function* gen(a: any): any {
  const b = a;
  a[60] = (a = [9, 8, 7], yield 1); yield [b, a];
  a[(a = [6], yield 2)] = 7; yield [b, a];
  const f = () => { a = [4]; return 5; };
  a[61] = f() + (yield 3); return [b, a];
}
{ const it = gen([3, 1, 2]); it.next(); line("yield", () => it.next(5).value); it.next(); line("yield index", () => it.next(50).value); it.next(); line("yield call", () => it.next(1).value); }
const tick = (v: number, f: () => void) => new Promise<number>((done) => setTimeout(() => { f(); done(v); }, 1));
const run = async () => {
  let a: number[] = [3, 1, 2]; const b = a;
  a[60] = await tick(5, () => { a = [9, 8, 7]; }); line("await", () => [b, a]);
  const c = a; a[await tick(60, () => { a = [6]; })] = 5; line("await index", () => [c, a]);
  const h = g; g[60] = await tick(5, () => { g = [9, 8, 7]; }); line("await module", () => [h, g]);
};
run();
