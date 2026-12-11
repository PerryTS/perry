// A loop body region whose entry tests read a string accumulator (s) next to a
// two-receiver guard path used to emit invalid IR (a block without terminator).
function f(ps: any[], n: any): string {
  let s = "";
  const ns: any[] = [];
  for (const { p: pp, name } of ps) {
    s += pp;
    ns.push({ name, ex: n.ex });
  }
  return s + ns.length;
}
console.log(f([{ p: "a", name: "q" }], { ex: 1 }));
console.log(f([{ p: "a", name: "q" }, { p: "bc", name: "r" }], { ex: 2 }));
console.log(f([], { ex: 3 }));
