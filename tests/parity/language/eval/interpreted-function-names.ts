// In code that is compiled at run time, an anonymous function or class takes
// the name of the binding or the property it is written for.
import vm from "node:vm";
const part = String(process.argv.length > 0 ? "" : "x");
const bodies = [
  "var a = () => 1; return a.name",
  "const a = function () {}; return a.name",
  "const a = class {}; return a.name",
  "const a = function q() {}; return a.name",
  "let a; a = () => 1; return a.name",
  "let a = (() => 1); return a.name",
  "let a; a ??= () => 1; return a.name",
  "const { a = () => 1 } = {}; return a.name",
  "const [a = class {}] = []; return a.name",
  "const f = (a = () => 1) => a.name; return f()",
  "const o = { a: () => 1, b: class {}, c: function () {}, ['x' + 1]: () => 1, 5: () => 1, 'k k': () => 1 }; return [o.a.name, o.b.name, o.c.name, o.x1.name, o[5].name, o['k k'].name].join()",
  "const o = {}; o.a = () => 1; return JSON.stringify(o.a.name)",
  "const a = (0, () => 1); return JSON.stringify(a.name)",
  "return JSON.stringify((() => 1).name)",
  "const a = () => 1; const b = a; return b.name",
];
for (const body of bodies) {
  console.log(body, "=>", new Function(part + body)(), vm.runInThisContext(part + "(() => {" + body + "})()"));
}
console.log(vm.runInNewContext(part + "const arrow = () => 1; class K {}; [arrow.name, K.name].join()"));
