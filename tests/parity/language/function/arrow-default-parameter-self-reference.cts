let ok = false;
try { ((x = x) => 1)(); } catch (e) { ok = e instanceof ReferenceError; }
console.log(ok ? "ok" : "bad");
