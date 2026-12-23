// DEC 250: a compiled program's built-in members are read-only. An argument
// of a `.call` / `.apply` site that replaces Function.prototype.call or
// .apply throws there: the member was read before the arguments, and the
// call never runs. The realm's own call and apply keep working.
function f() { return "f " + (this as any); }
function g() { return "g"; }
const realCall = Function.prototype.call;
const realApply = Function.prototype.apply;
function attempt(run: () => unknown) {
  try { console.log("ran", run()); } catch (e: any) { console.log(e.constructor.name, String(e.message).split(":")[0]); }
}
attempt(() => f.call("A", ((Function.prototype as any).call = g, 1)));
console.log(Function.prototype.call === realCall, f.call("B"));
attempt(() => f.apply("C", ((Function.prototype as any).apply = g, [])));
console.log(Function.prototype.apply === realApply, f.apply("D", []));
attempt(() => { (Function.prototype as any).call = g; return f.call("E"); });
console.log(f.call("F"), f.apply("G"));
// A redefinition or a deletion is refused too: the realm's own call and
// apply stay where every `.call` / `.apply` site reads them.
attempt(() => Object.defineProperty(Function.prototype, "call", { value: g }));
attempt(() => delete (Function.prototype as any).apply);
console.log(f.call("H"), f.apply("I", []));
