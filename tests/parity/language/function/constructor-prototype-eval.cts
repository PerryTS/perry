// Text run by eval reaches the names in scope: it may call compiled code, keep
// an instance or replace a method before, between and after the stores that fill
// a prototype object.
const t = (f) => { try { return String(f()) } catch (e) { return e.constructor.name } };
const dyn = (s) => process.argv.length > 99 ? "" : s; // not a constant text
function case1() {
  function P(n) { this.n = n; }
  function mk(n) { return t(() => new P(n).go(n)) }
  function other() { return "o" }
  const f = s => eval(s);
  console.log(f("mk(1)"), f("other()"));
  P.prototype.go = function (x) { return "go" + this.n + x };
  console.log(f("mk(2)"), mk(3), mk(4));
}
case1();
function case2() {
  function body(k) {
    function P(n) { this.n = n; }
    function mk(n) { return t(() => new P(n).go(n)) }
    const early = eval(dyn("mk(1)"));
    P.prototype.go = function (x) { return "go" + this.n + x + k };
    P.prototype.up = function (x) { return "up" + this.n + x };
    return [early, eval(dyn("mk(2)")), mk(3), new P(4).up(5)].join();
  }
  console.log(body("a"), body("b"));
}
case2();
function case3() {
  function P(n) { this.n = n; }
  P.prototype.go = function (x) { return "go" + this.n + x };
  const f = s => eval(s);
  const mk = n => t(() => new P(n).go(n));
  console.log(mk(1));
  f("P.prototype.go = function (x) { return 'new' + this.n + x }");
  console.log(mk(2), mk(3));
  f("delete P.prototype.go");
  console.log(mk(4));
}
case3();
function case4() {
  function body() {
    function P(n) { this.n = n; }
    P.prototype.go = function (x) { return "go" + this.n + x };
    const mk = n => t(() => new P(n).go(n));
    const a = mk(1);
    eval(dyn("P.prototype.go = function (x) { return 'new' + this.n + x }"));
    return [a, mk(2), mk(3)].join();
  }
  console.log(body(), body());
}
case4();
function case5() {
  function P(n) { this.n = n; }
  let old = null;
  function keep() { old = new P(1); return "kept" }
  const f = s => eval(s);
  console.log(f("keep()"));
  P.prototype = { go: function (x) { return "go" + this.n + x } };
  console.log(t(() => old.go(1)), t(() => new P(2).go(2)));
}
case5();
function case6() {
  function body() {
    function P(n) { this.n = n; }
    let old = null;
    function keep() { old = new P(1); return "kept" }
    const k = eval(dyn("keep()"));
    P.prototype = { go: function (x) { return "go" + this.n + x } };
    return [k, t(() => old.go(1)), t(() => new P(2).go(2))].join();
  }
  console.log(body(), body());
}
case6();
function case7() {
  const run = s => (0, eval)("(function () {" + s + "})()");
  function P(n) { this.n = n; }
  function mk(n) { return t(() => new P(n).go(n)) }
  console.log(t(() => run("return typeof mk + typeof P")));
  globalThis.mka = mk;
  console.log(t(() => run("return mka(1)")));
  P.prototype.go = function (x) { return "go" + this.n + x };
  console.log(t(() => run("return mka(2)")), mk(3));
  function body(k) {
    function L(n) { this.n = n; }
    function ml(n) { return t(() => new L(n).go(n)) }
    globalThis.mla = ml;
    const early = t(() => run("return mla(1)"));
    L.prototype.go = function (x) { return "lo" + this.n + x + k };
    return [early, t(() => run("return mla(2)")), ml(3)].join();
  }
  console.log(body("a"), body("b"));
  function R(n) { this.n = n; }
  R.prototype.go = function (x) { return "r" + this.n + x };
  const mr = n => t(() => new R(n).go(n));
  console.log(mr(1));
  globalThis.Ra = R;
  run("Ra.prototype.go = function (x) { return 'new' + this.n + x }");
  console.log(mr(2), mr(3));
}
case7();
function case8() {
  const run = s => new Function(s)();
  function P(n) { this.n = n; }
  function mk(n) { return t(() => new P(n).go(n)) }
  console.log(t(() => run("return typeof mk + typeof P")));
  globalThis.mkb = mk;
  console.log(t(() => run("return mkb(1)")));
  P.prototype.go = function (x) { return "go" + this.n + x };
  console.log(t(() => run("return mkb(2)")), mk(3));
  function body(k) {
    function L(n) { this.n = n; }
    function ml(n) { return t(() => new L(n).go(n)) }
    globalThis.mlb = ml;
    const early = t(() => run("return mlb(1)"));
    L.prototype.go = function (x) { return "lo" + this.n + x + k };
    return [early, t(() => run("return mlb(2)")), ml(3)].join();
  }
  console.log(body("a"), body("b"));
  function R(n) { this.n = n; }
  R.prototype.go = function (x) { return "r" + this.n + x };
  const mr = n => t(() => new R(n).go(n));
  console.log(mr(1));
  globalThis.Rb = R;
  run("Rb.prototype.go = function (x) { return 'new' + this.n + x }");
  console.log(mr(2), mr(3));
}
case8();
// The same with the names at module level.
function M(n) { this.n = n; }
let old = null;
function make(n) { return t(() => new M(n).go(n)) }
function keep() { old = new M(1); return "kept" }
const run = (s) => eval(s);
console.log(run("make(1)"), run("keep()"));
M.prototype = { go: function (x) { return "go" + this.n + x } };
M.prototype.up = function (x) { return "up" + this.n + x };
console.log(t(() => old.go(1)), run("make(2)"), make(3), new M(4).up(5));
run("M.prototype.up = function (x) { return 'new' + x }");
console.log(new M(4).up(5), run("new M(6).up(7)"));
