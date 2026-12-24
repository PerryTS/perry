// A class shares the writes of the catch parameter it captures, and a
// destructured catch parameter is assignable.
function t(name: string, f: () => any) { try { console.log(name, JSON.stringify(f())); } catch (e: any) { console.log(name, e.name, e.message); } }
const boom = (x: any) => { throw x; };
t("decl", () => { try { boom(5); } catch (e: any) { class B { m() { return e; } } const b = new B(); e = 6; return b.m(); } });
t("declBefore", () => { try { boom(5); } catch (e: any) { class B { m() { return e; } } e = 6; return new B().m(); } });
t("member", () => { try { boom(5); } catch (e: any) { class B { m() { e = 7; } } new B().m(); return e; } });
t("expr", () => { try { boom(5); } catch (e: any) { const b = new (class { m() { return e; } })(); e = 6; return b.m(); } });
t("exprMember", () => { try { boom(5); } catch (e: any) { new (class { m() { e++; } })().m(); return e; } });
t("exprVal", () => { try { boom(5); } catch (e: any) { const C = class { m() { return e; } }; const b = new C(); e = 6; return [b.m(), new C().m()]; } });
t("destr", () => { try { boom({ a: 1, b: [2] }); } catch ({ a, b: [c] }: any) { class B { m() { return [a, c]; } } const b = new B(); a = 6; c = 9; return b.m(); } });
t("field", () => { try { boom(5); } catch (e: any) { class B { x = e; f = () => e; } const b = new B(); e = 6; return [b.x, b.f(), new B().x]; } });
t("loop", () => { const fs: any[] = []; for (const i of [1, 2, 3]) { try { boom(i); } catch (e: any) { class B { m() { return e; } } fs.push(new B()); e = e * 10; } } return fs.map((b) => b.m()); });
t("nested", () => { try { boom(1); } catch (e: any) { try { boom(2); } catch (f: any) { class B { m() { return [e, f]; } } const b = new B(); e = 3; f = 4; return b.m(); } } });
t("closure", () => { try { boom(5); } catch (e: any) { class B { m() { return e; } } const b = new B(); const set = () => { e = 8; }; set(); return b.m(); } });
t("fin", () => { let r: any; try { boom(5); } catch (e: any) { class B { m() { return e; } } const b = new B(); try { e = 6; return b.m(); } finally { r = 1; e = 9; } } });
t("varSame", () => { try { boom(5); } catch (e) { var e: any = 6; class B { m() { return e; } } const b = new B(); e = 7; return b.m(); } });
t("ro", () => { try { boom(5); } catch (e: any) { class B { m() { return e; } } return new B().m(); } });
t("statics", () => { try { boom(5); } catch (e: any) { class B { static s = () => e; static { e = 6; } } const r = B.s(); e = 7; return [r, B.s()]; } });
t("obj", () => { try { boom(new Error("x")); } catch (e: any) { class B { m() { return e.message; } } const b = new B(); e = new Error("y"); return b.m(); } });
t("shorthand", () => { try { boom(5); } catch (e: any) { class B { m() { return { e }; } } const b = new B(); e += 1; e++; return b.m(); } });
async function as() { try { await null; boom(5); } catch (e: any) { class B { m() { return e; } } const b = new B(); await null; e = 6; await null; return b.m(); } }
async function asLoop() { const fs: any[] = []; for (const i of [1, 2, 3]) { try { await null; boom(i); } catch (e: any) { class B { m() { return e; } set(v: any) { e = v; } } const b = new B(); fs.push(b); await null; e = e * 10; if (i == 2) b.set(99); } } return fs.map((b) => b.m()); }
function* gn() { try { boom(5); } catch (e: any) { class B { m() { return e; } } const b = new B(); yield 1; e = 6; yield b.m(); } }
as().then((v) => console.log("async", v)).then(asLoop).then((v) => console.log("asyncLoop", v)).then(() => console.log("gen", [...gn()]));
try { boom(5); } catch (e: any) { class B { m() { return e; } } const b = new B(); e = 6; console.log("top", b.m()); }
class O { go() { try { boom(5); } catch (e: any) { class B { m() { return e; } } const b = new B(); e = 6; return b.m(); } } } t("in member", () => new O().go());
const T = (n:string,f:()=>any)=>{try{console.log(n,JSON.stringify(f()))}catch(e:any){console.log(n,String(e))}};
T("a",()=>{try{throw {a:1}}catch({a}:any){a=6;return a}});
T("b",()=>{try{throw {a:[2]}}catch({a:[c]}:any){c++;return c}});
T("c",()=>{try{throw [1,2,3]}catch([a,...r]:any){r=5;[a]=[9];return [a,r]}});
T("d",()=>{try{throw {}}catch({a=4}:any){const f=()=>{a+=1};f();f();return a}});
T("e",()=>{try{throw {k:1,z:2}}catch({k,...o}:any){o=3;k=[o];return k}});
try { throw { a: 1 }; } catch({a}:any){a=7;console.log("top",a)}
const C=async()=>{try{throw {a:1}}catch({a}:any){await 0;a=8;return a}};C().then(v=>console.log("async",v));
t("var in a loop", () => { const out: any[] = []; for (const i of [1, 2]) { try { boom(i); } catch (e) { class B { m() { return e; } } const b = new B(); for (const j of [3, 4]) { var e: any = i * j; out.push(b.m()); } e = "z"; out.push(b.m()); } } return [out, e]; });
t("var before", () => { var e: any = 1; try { boom(5); } catch (e: any) { class B { m() { return e; } } const b = new B(); e = 6; return [b.m(), (() => e)()]; } });
t("var around", () => { var e: any = 1; const r: any[] = []; try { boom(5); } catch (e: any) { class B { m() { return e; } } const b = new B(); e = 6; r.push(b.m()); } class D { m() { return e; } } const d = new D(); e = 2; return [...r, d.m()]; });
t("inner function", () => { try { boom(5); } catch (e: any) { class B { m() { return e; } } function set() { e = e + 1; } const b = new B(); set(); return b.m(); } });
