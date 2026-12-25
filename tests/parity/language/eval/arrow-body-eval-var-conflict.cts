let ok = false;
try { (() => { let x; eval("var x;"); })(); } catch (e) { ok = e instanceof SyntaxError; }
console.log(ok ? "ok" : "bad");
