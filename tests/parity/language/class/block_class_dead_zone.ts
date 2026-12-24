// A class is in its dead zone for a function declaration that runs before the
// class does (#17770).
const T = (n: string, f: () => any) => { try { console.log(n, f()); } catch (e: any) { console.log(n, e.name, e.message); } };
try {
  { make(); class Plain { x = 1 } function make() { return new Plain(); } }
  console.log("no error");
} catch (e: any) { console.log(e.name, e.message); }
T("fn block", () => { { make(); class P { x = 1 } function make() { return new P(); } } return "no"; });
T("fn body", () => { make(); class P { x = 1 } function make() { return new P(); } return "no"; });
T("captured", () => { const v = 2; { make(); class P { x = v } function make() { return new P(); } } return "no"; });
T("static", () => { { make(); class P { static x = 1 } function make() { return P.x; } } return "no"; });
T("typeof", () => { { make(); class P { static x = 1 } function make() { return typeof P; } } return "no"; });
T("instanceof", () => { { make(); class P { static x = 1 } function make() { return ({}) instanceof P; } } return "no"; });
T("extends", () => { { make(); class P { static x = 1 } function make() { return class Q extends P {}; } } return "no"; });
T("static call", () => { { make(); class P { static x() {return 1;} } function make() { return P.x(); } } return "no"; });
T("arrow", () => { { const mk = () => new P(); mk(); class P { x = 1 } } return "no"; });
T("after", () => { { class P { x = 1 } return make().x; function make() { return new P(); } } });
T("switch", () => { switch (1 as number) { case 1: make(); class P { x = 1 } function make() { return new P(); } } return "no"; });
T("loop", () => { let n = 0; for (let i = 0; i < 2; i++) { if (i) n += make().x; else { try { make(); n += 100; } catch { n += 10; } } class P { x = 1 } n += make().x; function make() { return new P(); } } return n; });
T("direct", () => { { new P(); class P { x = 1 } } return "no"; });
T("nested", () => { { make(); class P { x = 1 } function make() { return (() => new P())(); } } return "no"; });
T("through another function", () => { { outer(); class P { x = 1 } function outer() { return make(); } function make() { return new P(); } } return "no"; });
T("static state", () => { { try { make(); } catch {} class P { static n = 0; constructor() { P.n++; } } function make() { return new P(); } make(); make(); return P.n; } });
T("identity", () => { { try { make(); } catch {} class P { x = 1 } function make() { return new P(); } return make() instanceof P && make().constructor === P; } });
