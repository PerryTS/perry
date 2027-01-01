// A known array runs the method that was read before an argument replaced it.
const inst = (a: any, k: string, v: any) => { a[k] = () => "replaced"; return v; };
const J = (n: string, v: any) => console.log(n, JSON.stringify(v));
const mk = () => [3, 1, 2]; const cb = (x: number) => x + 1, p = (x: number) => x > 1;
{ const a = mk(); J("slice", a.slice(inst(a, "slice", 1))); } { const a = mk(); J("slice2", a.slice(0, inst(a, "slice", 1))); }
{ const a = mk(); J("indexOf", a.indexOf(inst(a, "indexOf", 1))); } { const a = mk(); J("lastIndexOf", a.lastIndexOf(inst(a, "lastIndexOf", 1))); }
{ const a = mk(); J("includes", a.includes(inst(a, "includes", 1))); } { const a = mk(); J("join", a.join(inst(a, "join", "-"))); }
{ const a = mk(); J("concat", a.concat(inst(a, "concat", [1]))); } { const a = mk(); J("at", a.at(inst(a, "at", 1))); }
{ const a = mk(); J("fill", [...a.fill(inst(a, "fill", 1))]); } { const a = mk(); J("unshift", a.unshift(inst(a, "unshift", 1))); }
{ const a = mk(); J("push", a.push(inst(a, "push", 1))); } { const a = mk(); J("splice", a.splice(0, inst(a, "splice", 1))); }
{ const a = mk(); J("with", a.with(0, inst(a, "with", 1))); } { const a = mk(); J("toSpliced", a.toSpliced(0, inst(a, "toSpliced", 1))); }
{ const a = mk(); J("copyWithin", [...a.copyWithin(0, inst(a, "copyWithin", 1))]); } { const a = mk(); J("flat", a.flat(inst(a, "flat", 1))); }
{ const a = mk(); J("map", a.map(inst(a, "map", cb))); } { const a = mk(); J("filter", a.filter(inst(a, "filter", p))); }
{ const a = mk(); J("find", a.find(inst(a, "find", p))); } { const a = mk(); J("findIndex", a.findIndex(inst(a, "findIndex", p))); }
{ const a = mk(); J("findLast", a.findLast(inst(a, "findLast", p))); } { const a = mk(); J("findLastIndex", a.findLastIndex(inst(a, "findLastIndex", p))); }
{ const a = mk(); J("some", a.some(inst(a, "some", p))); } { const a = mk(); J("every", a.every(inst(a, "every", p))); }
{ const a = mk(); J("reduce", a.reduce((x, y) => x + y, inst(a, "reduce", 0))); } { const a = mk(); J("reduceRight", a.reduceRight((x, y) => x + y, inst(a, "reduceRight", 0))); }
{ const a = mk(); J("flatMap", a.flatMap(inst(a, "flatMap", (x: number) => [x]))); } { const a = mk(); J("sort", [...a.sort(inst(a, "sort", (x: number, y: number) => x - y))]); }
{ const a = mk(); J("toSorted", a.toSorted(inst(a, "toSorted", (x: number, y: number) => x - y))); } { const a = mk(); let s = 0; J("forEach", a.forEach(inst(a, "forEach", (x: number) => { s += x; }))); J("s", s); }
{ const a = mk(); J("reverse", [...(a as any).reverse(inst(a, "reverse", 1))]); } { const a = mk(); J("entries", [...(a as any).entries(inst(a, "entries", 1))]); }
{ const a = mk(); J("toString", (a as any).toString(inst(a, "toString", 1))); }
