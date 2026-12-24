// Receivers whose own keys lack hasOwnProperty but whose chain does not give the
// intrinsic: each site separate, so one refusal does not hide another.
function show(e) { console.log(e instanceof TypeError ? "TE" : "other " + e); }
// 1. a literal with a null prototype
function f1() { const o = { __proto__: null, a: 1 }; try { console.log(o.hasOwnProperty("a")); } catch (e) { show(e); } }
// 2. Object.create of a prototype whose own chain ends in null
function f2() { const p = Object.create(null); const o = Object.create(p); o.a = 1; try { console.log(o.hasOwnProperty("a")); } catch (e) { show(e); } }
// 3. Object.create of a literal that later gets the key
function f3() { const p = { q: 1 }; const o = Object.create(p); o.a = 1; p.hasOwnProperty = function (k) { return "p:" + k; }; console.log(o.hasOwnProperty("a")); }
// 4. a literal prototype holding the method
function f4() { const p = { hasOwnProperty(k) { return "lit:" + k; } }; const o = { __proto__: p, a: 1 }; console.log(o.hasOwnProperty("a")); }
// 5. a function-made prototype holding the method
function F() { this.a = 1; }
F.prototype.hasOwnProperty = function (k) { return "F:" + k; };
function f5() { const o = new F(); console.log(o.hasOwnProperty("a")); }
f1(); f2(); f3(); f4(); f5();
