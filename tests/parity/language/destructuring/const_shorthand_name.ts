// A name that a `const` declaration binds with the shorthand `{ name }` cannot
// be assigned, as every other name of a pattern.
const attempt = (name: string, run: () => any) => {
  try {
    console.log(name, run());
  } catch (e: any) {
    console.log(name, e.name, e.message.startsWith("Assignment to constant variable"));
  }
};
const source: any = { a: 1, list: [{ b: 2 }] };

attempt("shorthand", () => { const { a } = source; (a as any) = 2; return "no error"; });
attempt("compound", () => { const { a } = source; (a as any) += 2; return "no error"; });
attempt("update", () => { const { a } = source; (a as any)++; return "no error"; });
attempt("default", () => { const { c = 3 } = source; (c as any) = 2; return "no error"; });
attempt("nested", () => { const { list: [{ b }] } = source; (b as any) = 2; return "no error"; });
attempt("beside a rest", () => { const { a, ...rest } = source; (a as any) = 2; return rest; });
attempt("closure", () => { const { a } = source; const write = () => { (a as any) = 2; }; write(); return "no error"; });
attempt("earlier closure", () => { const write = () => { (a as any) = 2; }; const { a } = source; write(); return "no error"; });
attempt("pattern target", () => { const { a } = source; [a as any] = [2]; return "no error"; });
attempt("read", () => { const { a, c = a + 1 } = source; return [a, c].join(); });

attempt("let", () => { let { a, c = 3 } = source; a = 5; c++; return [a, c].join(); });
attempt("var", () => { var { a } = source; a = 5; return a; });
attempt("parameter", () => (({ a, c = 3 }: any) => { a = 5; c++; return [a, c].join(); })(source));
attempt("catch", () => { try { throw source; } catch ({ a }: any) { a = 5; return a; } });
attempt("of let", () => { for (let { b } of source.list) { b = 5; return b; } });
attempt("shadowed", () => { const { a } = source; { let a = 1; a = 7; return a; } });

const { a, list: [{ b = 0 }] } = source;
attempt("module", () => { (a as any) = 2; return "no error"; });
attempt("module, nested", () => { (b as any)++; return "no error"; });
export const { list } = source;
attempt("exported", () => { (list as any) = 2; return "no error"; });
console.log(a, b, list.length);
