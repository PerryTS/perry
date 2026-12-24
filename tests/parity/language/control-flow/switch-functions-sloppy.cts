// Functions declared in a `switch`, in sloppy mode: the function's own scope gets the binding too, when the declaration is reached.
const t = (name, f) => { const r = []; for (let n = 0; n < 4; n++) { try { r.push(String(JSON.stringify(f(n)))); } catch (e) { r.push(e.name + " " + e.message); } } console.log(name, "|", r.join(" / ")); };
t("this", function () { return (function () { return this === undefined; })(); });
t("called from a later case", (n) => { switch (n) { case 0: function g() { return n; } case 1: return g(); } return typeof g; });
t("after the switch", (n) => { switch (n) { case 0: function g() { return n; } break; case 1: break; default: return typeof g; } return typeof g; });
t("before the switch", (n) => { const before = typeof g; switch (n) { case 0: case 1: function g() { return n; } } return [before, typeof g]; });
t("same name twice", (n) => { switch (n) { case 0: function g() { return "first"; } return g(); case 1: function g() { return "second"; } default: return g(); } });
t("assigned inside", (n) => { switch (n) { case 0: g = 1; function g() {} g = 2; } return typeof g; });
t("captures a later let", (n) => { let r; switch (n) { case 0: function g() { return x; } case 1: try { g(); } catch (e) { r = e.name; } let x = n; r += g(); } return r + typeof g; });
t("in a loop", (n) => { const r = []; for (let i = 0; i < 3; i++) switch (i) { case n: function g() { return i; } default: r.push(g()); } return [r, typeof g]; });
