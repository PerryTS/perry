// Regression test for #5521: two codegen bugs that together broke bcryptjs's Blowfish core
// (`hashSync` returned `undefined`, then the cipher computed a wrong digest).
// Bug 1: a forward-referenced callee must still have its missing trailing
// args padded to `undefined`. `sync` is lowered before `inner` is defined.
function sync(a, b) {
  return inner(a, b);
}
function inner(a, b, callback, prog) {
  // `callback`/`prog` were never passed → must read as `undefined`, not 0.
  return (typeof callback) + "," + (typeof prog);
}
console.log("A=" + sync("p", "s"));

// Bug 2: a parameter reassigned in the enclosing scope and captured by a
// hoisted function declaration must share a boxed cell (closure sees the
// reassigned value, not the entry snapshot). This is bcryptjs `_crypt`'s
// exact `rounds = (1 << rounds) >>> 0` shape.
function crypt(rounds) {
  rounds = (1 << rounds) >>> 0;     // 12 -> 4096
  function next() { return rounds; } // hoisted decl capturing `rounds`
  return next();
}
console.log("B=" + crypt(12));

// Plain f64 reassignment captured by a hoisted decl — same boxing path.
function f(x) {
  x = x * 2;
  function g() { return x; }
  return g();
}
console.log("C=" + f(21));

// Loop-driven mutation of a captured parameter (the bcryptjs round loop
// shape): closure reads the live value across iterations.
function loop(n) {
  var acc = 0;
  function step() { acc = acc + n; }
  for (var i = 0; i < 4; i++) step();
  return acc;
}
console.log("D=" + loop(10));
