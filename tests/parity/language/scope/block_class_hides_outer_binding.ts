// A class declared in a block hides a catch parameter, a local or a parameter of the same name only there.
try { throw 1; } catch (e) { { class e { static t = 5; } console.log((e as any).t, new e() instanceof e); } console.log(e); }
try { throw [1, 2]; } catch ([p, q]) { { class p { static t = 6; m() { return p.t; } } console.log(new p().m(), q); } console.log(p); }
function f() { try { throw 1; } catch (e) { { class e { static t = 7; } console.log((e as any).t); } console.log(e); } }
f();
try { throw 2; } catch (e) { const g = () => { { class e { static t = 8; } return (e as any).t; } }; console.log(g(), e); }
try { throw 3; } catch (e) { { const h = () => (e as any).t; class e { static t = 9; } console.log(h()); } console.log(e); }
try { throw 4; } catch (e) { { class e { static t = 1; } } { class e { static t = 2; } console.log((e as any).t); } console.log(e); }
try { throw 5; } catch (e) { try { throw 6; } catch (e) { { class e { static t = 3; } console.log((e as any).t); } console.log(e); } console.log(e); }
try { throw 7; } catch (e) { switch (1) { case 1: class e { static t = 4; } console.log((e as any).t); } console.log(e); }
{ let w = 3; { class w { static t = 8; } console.log((w as any).t); } console.log(w); }
for (let i = 0; i < 1; i++) { { class i { static t = 9; } console.log((i as any).t); } console.log(i); }
function locals() {
  let w: any = 3;
  { class w { static t = 8; m() { return w.t; } } console.log((w as any).t, new w().m(), new w() instanceof w, typeof w); }
  console.log(w);
  for (let i = 0; i < 2; i++) { { class i { static t = 9; } console.log((i as any).t); } console.log(i); }
  if (w) { class w { static t = 10; } console.log((w as any).t); }
  switch (w) { case 3: { class w { static t = 11; } console.log((w as any).t); } }
  { const h = () => (w as any).t; class w { static t = 12; } console.log(h()); }
  { class w { v = w1; } var w1 = 5; console.log(new w().v); }
  { const cap = 6; class w { m() { return cap; } } console.log(new w().m()); w.prototype.m = () => 7; console.log(new w().m()); }
  { let w: any = 1; w++; { class w extends Array {} console.log(new w().length); } console.log(w); }
  w = 4; console.log(w);
}
locals(); locals();
function g(p: any) { { class p { static t = 1; } console.log((p as any).t); } return p; }
console.log(g(9));
function k(p: any) { return [1, 2].map((x) => { { class p { static t = x; } return (p as any).t; } }).concat(p); }
console.log(k(9));
