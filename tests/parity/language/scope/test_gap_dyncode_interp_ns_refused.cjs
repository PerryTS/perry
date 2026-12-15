// R-INTERP-NS (owner 2026-12-13): code perry's interpreter runs (`new
// Function`, `eval`, `vm`) does not replace, delete, redefine or relink a
// built-in member of a namespace (Math, JSON, Reflect, Atomics, Intl, a
// constructor's statics), of the global object, or of a built-in node
// module; it may add new members. Perry throws a TypeError where Node lets
// the write through. The same writes from compiled code keep working, also
// when a built-in runs compiled code for interpreted code. `console` is not
// under the rule.
function interp(src) {
  try {
    new Function("require", src)(require);
    return "ok";
  } catch (e) {
    return e.constructor.name + ": " + e.message;
  }
}

console.log(interp("JSON.stringify = function () { return 'x'; }"));
console.log(interp("delete Math.max"));
console.log(interp("Object.defineProperty(Reflect, 'get', { value: 1 })"));
console.log(interp("globalThis.Promise = 1"));
console.log(interp("Object.setPrototypeOf(Math, null)"));
console.log(interp("require('util').format = function () { return 'x'; }"));
console.log(interp("process.nextTick = function () {}"));
console.log(JSON.stringify({ a: 1 }), typeof Math.max, typeof Reflect.get, typeof Promise);
console.log(require("util").format("%s!", "util"));

// Adding a new member is allowed, and so is changing it again.
console.log(new Function("Math.clampX = 1; Math.clampX = 2; return Math.clampX")());
// console is not under the rule: interpreted code may add to it.
console.log(interp("console.insX = 1"));

// A compiled callback a built-in runs for interpreted code writes as
// compiled code.
function compiledWriter() {
  Math.hypot = function () { return "compiled"; };
}
new Function("cb", "[1].forEach(cb)")(compiledWriter);
console.log(Math.hypot());
