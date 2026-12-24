// `[...g()]` and `Array.from(g())` of a local `g`: one that only holds
// generators, and one that is also given something else.
const show = (label: string, run: () => any) => {
  try {
    console.log(label, JSON.stringify(run()));
  } catch (error: any) {
    console.log(label, error.name);
  }
};
const both = (g: any) => [[...g()], Array.from(g())];

show("declared", () => {
  function* g() { yield 1; yield 2; }
  return [[...g()], Array.from(g()), [0, ...g(), 3]];
});
show("captured", () => {
  let n = 0;
  function* g() { yield n++; }
  const again = () => [...g()];
  return [again(), [...g()], again(), n];
});
show("recursive", () => {
  function* g(n: number): any { yield [n]; if (n) yield [...g(n - 1)]; }
  return [...g(2)];
});
show("reassigned", () => {
  let g: any = function* () { yield 1; };
  const before = [...g()];
  g = () => new Set([5, 6]);
  return [before, [...g()], Array.from(g())];
});
show("reassigned in a closure", () => {
  function* g() { yield 1; }
  const change = () => { (g as any) = () => "ab"; };
  const before = [...g()];
  change();
  return [before, [...g()], Array.from(g())];
});
show("another generator", () => {
  let g = function* () { yield 1; };
  const before = [...g()];
  g = function* () { yield 2; };
  return [before, [...g()]];
});
show("a loop head writes it", () => {
  let g: any = function* () { yield 1; };
  const all: any[] = [];
  for (g of [() => [7], () => "xy"]) all.push([...g()], Array.from(g()));
  return all;
});
show("parameter", () => [both(() => [9]), both(function* () { yield 8; })]);
show("parameter of its name", () => {
  function* g() { yield 1; }
  const f = (g: any) => [...g()];
  return [[...g()], f(() => new Map([[1, 2]]))];
});
show("parameter in a default", () => {
  function f(g: any, first = [...g()]) {
    return [first, [...g()]];
  }
  return f(() => ["p"]);
});
show("catch parameter", () => {
  function* g() { yield 1; }
  try {
    throw () => ["caught"];
  } catch (g: any) {
    return [...g()];
  }
});
show("not iterable", () => {
  function* g() { yield 1; }
  const kept = [...g()];
  (g as any) = () => 5;
  return [kept, [...g()]];
});
show("own @@iterator", () => {
  function* g() { yield 1; }
  (g as any).prototype[Symbol.iterator] = () => ["own"][Symbol.iterator]();
  return [[...g()], Array.from(g())];
});
show("one per iteration", () => {
  const all: any[] = [];
  for (let i = 0; i < 3; i++) {
    function* g() { yield i; }
    all.push([...g()], () => [...g()]);
  }
  return all.map((x) => (typeof x === "function" ? x() : x));
});

function loopHeadInitializer() {
  for (let g: any = () => [2]; ; ) {
    const result = [[...g()], Array.from(g())];
    g = function* () { yield 1; };
    return [result, [...g()]];
  }
}
console.log("loop head initializer", JSON.stringify(loopHeadInitializer()));
function iteratorThroughAnAlias() {
  const g: any = function* () { yield 1; };
  const h = g;
  h.prototype[Symbol.iterator] = () => [2][Symbol.iterator]();
  return [[...g()], Array.from(g())];
}
console.log("iterator through an alias", JSON.stringify(iteratorThroughAnAlias()));
