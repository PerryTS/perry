// The names a program sees (fn.name, the frames of err.stack) are source
// names, however alike the callables around them are called. `frames` itself is
// left out: an inlined call may have no frame of its own.
function frames(limit: number): string {
  const lines = String(new Error("x").stack).split("\n").slice(1);
  return lines
    .map((line) => /at (?:async )?([^\s(]+)/.exec(line)?.[1] ?? "?")
    .filter((name) => name !== "frames")
    .slice(0, limit)
    .join(" < ");
}

function c(x: any) {
  const a_b = () => [frames(1), x];
  return a_b;
}
function a_c(x: any) {
  const b = () => [frames(1), x];
  const $ = () => [frames(1), x];
  const \u00e9t\u00e9 = () => [frames(1), x];
  return [b, $, \u00e9t\u00e9];
}
function twice(x: any) {
  const out: any[] = [];
  {
    const same = () => [frames(1), x, 1];
    out.push(same);
  }
  {
    const same = () => [frames(1), x, 2];
    out.push(same);
  }
  return out;
}

for (const f of [c(1), ...a_c(2), ...twice(3)]) {
  console.log(f.name, JSON.stringify(f()));
}

const literal: any = {
  "a b": () => frames(0),
  "..b": () => frames(0),
  ".a0": () => frames(0),
  method() {
    const inner = () => frames(1);
    return [inner.name, inner()];
  },
};
console.log(JSON.stringify(Object.keys(literal).map((k) => literal[k].name)));
console.log(JSON.stringify(literal.method()));

class a_b {
  #hidden = () => frames(0);
  field = () => frames(0);
  names() {
    const own = () => frames(1);
    return [this.#hidden.name, this.field.name, own.name, own()];
  }
}
console.log(JSON.stringify(new a_b().names()));
console.log(JSON.stringify([(() => 1).name, ((x: any) => x).name]));
