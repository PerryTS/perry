let ok = false;
try { ((a = eval("var a = 42")) => 1)(); } catch (e) { ok = e instanceof SyntaxError; }
console.log(ok ? "ok" : "bad");
