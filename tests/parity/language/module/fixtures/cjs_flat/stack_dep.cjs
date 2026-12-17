// A CommonJS module's top level is Node's `Object.<anonymous> (<path>)`
// frame, flat or in a factory: stack-parsing libraries read the file name.
// Functions and class methods of the module keep their own frames.
function caller() {
  return new Error("x").stack.split("\n");
}
const frame = (lines, file) => lines.some((l) => l.includes("Object.<anonymous> (") && l.includes(file));
const named = (lines, name) => lines.some((l) => l.trim().startsWith("at " + name + " ") || l.trim().startsWith("at Thrower." + name + " "));
class Thrower {
  boom() {
    throw new Error("method");
  }
}
function fails() {
  throw new Error("fn");
}
const stackOf = (f) => {
  try {
    f();
  } catch (e) {
    return e.stack.split("\n");
  }
  return [];
};
exports.top = frame(caller(), "stack_dep.cjs");
exports.caller = caller;
exports.frame = frame;
exports.methodFrame = named(stackOf(() => new Thrower().boom()), "boom");
exports.fnFrame = named(stackOf(fails), "fails");
exports.fails = fails;
