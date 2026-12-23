// Module variables, generator and catch parameters, and pattern bindings that a
// function assigns only by `>>> 0` hold their earlier value until then.
const n = Number("-1");
let conf: any; function load() { const old = { k: conf }; conf = null; return old; }
let seed: number | undefined; function next(x: number) { if (seed === undefined) seed = x >>> 0; return seed; }
load(); console.log("module", next(Number("5")), next(6));
function* after(v?: any) { yield v === undefined; const before = v; yield 1; v = n >>> 0; yield [before, v]; }
console.log("generator parameter", [...after()], [...after("a")]);
function caught() { try { throw "text"; } catch (e: any) { const first = typeof e; e = n >>> 0; return [first, e]; } }
console.log("catch", caught());
function each(xs: any[]) { const out: any[] = []; for (let x of xs) { out.push(x === null); x = n >>> 0; out.push(x); } return out; }
console.log("for of", each([null, 1]));
function pattern([a, b]: any[]) { const e = a === undefined; a = n >>> 0; b = b === null ? 1 >>> 0 : 2 >>> 0; return [e, a, b]; }
console.log("pattern", pattern([undefined, null]));
function late() { const e = v === undefined; var v: any = n >>> 0; return [e, v]; }
console.log("var", late());
function unset(take: boolean) { let v: any; if (take) v = n >>> 0; return [v === undefined, v]; }
console.log("unset", unset(false), unset(true));
export {};
