// A CommonJS module that is loaded again has other classes: an instance of the
// first load is refused by the private accesses of the second, and the reverse.
const attempt = (label, f) => {
  try { console.log(label, f()); } catch (e) { console.log(label, e.constructor.name); }
};
const first = require("./fixtures/reloaded-private-access.cjs");
delete require.cache[require.resolve("./fixtures/reloaded-private-access.cjs")];
const second = require("./fixtures/reloaded-private-access.cjs");
console.log(first.run, second.run, first.Box === second.Box, first.Expr === second.Expr);
for (const kind of ["Box", "Expr"]) {
  const a = new first[kind]();
  const b = new second[kind]();
  for (const [name, on, arg] of [["a,a", a, a], ["a,b", a, b], ["b,a", b, a], ["b,b", b, b]]) {
    for (const method of ["isSame", "has", "read", "write", "bump", "call", "tag"]) {
      if (method in on) attempt(`${kind} ${name} ${method}`, () => on[method](arg, 5));
    }
  }
}
