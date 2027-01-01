const run = (name: string, f: () => any) => {
  try { console.log(name, String(f().length)); } catch (e: any) { console.log(name, e.name, e.message); }
};
run("two", () => [Symbol("a"), Symbol("b")].sort());
run("mixed", () => [2, Symbol("a"), 1].sort());
run("one", () => [Symbol("a")].sort());
run("one and undefined", () => [undefined, Symbol("a")].sort());
run("toSorted", () => [Symbol("a"), 1].toSorted());
run("array-like", () => Array.prototype.sort.call({ length: 2, 0: Symbol("a"), 1: 1 } as any));
run("comparator", () => [Symbol("a"), Symbol("b")].sort(() => 0));
const kept: any[] = [3, Symbol("k"), 1];
try { kept.sort(); } catch {}
console.log(kept[0], typeof kept[1], kept[2]);
