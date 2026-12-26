// An arguments object inherits from Object.prototype: it has no Array method.
const T = (n: string, f: () => any) => { let r; try { r = JSON.stringify(f()); } catch (e: any) { r = e.name; } console.log(n, r); };
function noSlice(this: any, ..._: any[]) { const a: any = arguments; return a.slice(); }
for (const m of ["slice", "map", "concat", "push", "pop", "shift", "forEach", "join", "at", "indexOf", "includes", "filter", "reverse", "sort", "splice", "reduce", "fill", "find", "some", "every", "flat", "keys", "values", "entries", "unshift", "lastIndexOf", "toSorted", "with", "flatMap", "findIndex", "findLast", "reduceRight", "copyWithin", "toReversed", "toSpliced"])
  T("arguments dyn " + m, () => (function (this: any) { const a: any = arguments; return [typeof a[m], a[m]((x: any) => x)]; } as any)(1, 2));
T("arguments.slice", () => (noSlice as any)(1, 2));
T("arguments.slice typeof", () => (function () { return typeof (arguments as any).slice; } as any)(1));
T("arguments.map", () => (function () { return (arguments as any).map((x: any) => x); } as any)(1));
T("arguments.concat", () => (function () { return (arguments as any).concat(1); } as any)(1));
T("arguments.push", () => (function () { return (arguments as any).push(1); } as any)(1));
T("arguments.pop", () => (function () { return (arguments as any).pop(); } as any)(1));
T("arguments.join", () => (function () { return (arguments as any).join(); } as any)(1));
T("arguments.forEach", () => (function () { return (arguments as any).forEach(() => {}); } as any)(1));
T("arguments.at", () => (function () { return (arguments as any).at(0); } as any)(1));
T("arguments.indexOf", () => (function () { return (arguments as any).indexOf(1); } as any)(1));
T("arguments.includes", () => (function () { return (arguments as any).includes(1); } as any)(1));
T("arguments.filter", () => (function () { return (arguments as any).filter(() => true); } as any)(1));
T("arguments.shift", () => (function () { return (arguments as any).shift(); } as any)(1));
T("arguments.reduce", () => (function () { return (arguments as any).reduce((a: any) => a); } as any)(1));
T("arguments own slice", () => (function () { const a: any = arguments; a.slice = () => "own"; return a.slice(); } as any)(1));
T("arguments proto", () => (function () { const a: any = arguments; Object.setPrototypeOf(a, Array.prototype); return a.slice(); } as any)(1, 2));
T("arguments borrowed", () => (function () { return Array.prototype.slice.call(arguments); } as any)(1, 2));
T("arguments alias", () => (function () { const a: any = arguments; const r = []; for (let i = 0; i < 2; i++) r.push(typeof a.slice); return r; } as any)(1, 2));
// Borrowed forms read the arguments object as an array-like.
const borrowed: any = [].slice;
T("literal slice.call", () => (function (..._: any[]) { return ([] as any).slice.call(arguments, 1); })(1, 2, 3));
T("prototype slice.apply", () => (function (..._: any[]) { return Array.prototype.slice.apply(arguments, [1, 2]); })(1, 2, 3));
T("held slice.call", () => (function (..._: any[]) { return borrowed.call(arguments, 1); })(1, 2, 3));
