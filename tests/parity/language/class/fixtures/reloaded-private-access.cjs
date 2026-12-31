globalThis.moduleRuns = (globalThis.moduleRuns || 0) + 1;
const run = globalThis.moduleRuns;
class Box {
  #x = 1;
  #run = run;
  #add(n) { return this.#x + n; }
  isSame(o) { return o instanceof Box; }
  has(o) { return #x in o; }
  read(o) { return o.#x; }
  write(o, v) { o.#x = v; return o.#x; }
  bump(o) { o.#x += 2; return o.#x; }
  call(o) { return o.#add(10); }
  tag(o) { return o.#run; }
}
const Expr = class {
  #x = 1;
  read(o) { return o.#x; }
  write(o, v) { o.#x = v; return o.#x; }
};
module.exports = { Box, Expr, run };
