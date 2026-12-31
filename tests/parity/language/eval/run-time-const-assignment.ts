// Assigning to a `const` of a text the compiler does not see throws.
import * as vm from "node:vm";

const tail = "\n//" + process.argv.length;
const R = (body: string, ...args: any[]) => {
  try {
    console.log(JSON.stringify(new Function(body + tail)(...args)));
  } catch (error: any) {
    console.log(`${error?.name}: ${error?.message}`);
  }
};
R("const a = 1; a = 2; return a");
R("'use strict'; const a = 1; a = 2");
R("const a = 1; a++");
R("const a = 1; a += 1");
R("const a = 1; a ||= 2; return a");
R("const a = 0; a ||= 2; return a");
R("const a = 1; [a] = [2]");
R("const { a, b: [c] } = { a: 1, b: [2] }; try { c = 3 } catch (e) { return [a, c, e.message] }");
R("const a = 1; for (a of [2]) ;");
R("for (const i = 0; i < 2; i++) ;");
R("for (const x of [1]) x = 2");
R("for (const k in { a: 1 }) k = 2");
R("var log = []; const a = 1; try { a = (log.push('right'), 2) } catch (e) { log.push(e.name) } return log.concat(a)");
R("a = 1; const a = 2");
R("const a = 1; { let a = 2; a = 3; return a }");
R("{ const a = 1; (() => { a = 2 })() }");
R("const a = 1; return eval('a = 2')");
R("eval('const a = 1; a = 2')");
R("'use strict'; eval('const a = 1; a = 2')");
R("switch (1) { case 1: const a = 1; a = 2 }");
R("try { throw 1 } catch (e) { const a = e; e = 2; a = e }");
R("try { throw 1 } catch ({ a = 5 }) { const b = a; a = 6; return [a, b] }");
R("return (({ p }, q = p) => { const a = p; let b = q; b = 7; p = 8; try { a = 9 } catch (e) { return [a, b, p, e.name] } })({ p: 1 })");
R("return (({ p }) => { let b = p; function f() { return c } const c = 4; return [b, f()] })({ p: 1 })");
R("class A { static { const a = 1; try { a = 2 } catch (e) { this.e = e.name } } } A.e += '!'; const r = A.e; A = 0; return [r, A]");
for (const parameters of ["", "x = 0", "{ y } = {}", "...z"]) {
  R(`return ((function (${parameters}) { const arguments = 1; try { arguments = 2 } catch (e) { return [arguments, e.name] } })())`);
  R(`return ((function (${parameters}) { let arguments = 1; arguments = 2; return arguments })())`);
  R(`return ((function (${parameters}) { const early = arguments; let arguments = 1 })())`);
}
R("return (function (n = arguments.length) { const arguments = 5; return [n, arguments] })(undefined, 2)");
R("return ((g = () => typeof c) => { const c = 1; return [g(), typeof c] })()");
R("return ((x = 0) => { const a = 1; var f = 2; function f() { return a } eval('var v = 3; f = 4'); return [f, v, a] })()");
R("return (function f() { f = 1; return typeof f })()");
R("'use strict'; return (function f() { f = 1 })()");
R("return new (class B { m() { B = 1 } })().m()");
R("const f = function () { return 1 }; f = 2");
const names = Array.from({ length: 80 }, (_, i) => `v${i}`);
R(`const ${names.map((n, i) => `${n} = ${i}`).join(", ")}; let w = 1; w = 2; try { v79 = 1 } catch (e) { return [v0, v79, w, e.name] }`);

const context = vm.createContext({});
for (const text of ["const a = 1; let b = 2", "a = 3", "b = 4", "[a, b].join()", "const c = 1, d = 2; c + d", "d = 1", "(() => { c = 5 })()"]) {
  try {
    console.log(vm.runInContext(text + tail, context));
  } catch (error: any) {
    console.log(`${error?.name}: ${error?.message}`);
  }
}
