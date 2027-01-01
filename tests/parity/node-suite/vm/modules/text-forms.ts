// parity-node-argv: --experimental-vm-modules --no-warnings
// parity-env: PERRY_EXPERIMENTAL_VM_MODULES=1
import * as vm from "node:vm";

// What a module text may hold, and the modules held elsewhere than in a const.
async function load(source: string, linker: any = () => {}, options: any = {}) {
  const module = new vm.SourceTextModule(source, options);
  await module.link(linker);
  await module.evaluate();
  return module;
}
const show = (label: string, module: any) => {
  const namespace: any = module.namespace;
  console.log(label, module.status, Object.keys(namespace).map((key) => `${key}=${JSON.stringify(namespace[key])}`).join(" "));
};

show("literals:", await load("export const object = { a: 1, b: { c: 2 } }; export const array = [1, 2, 3].map((x) => x * 2);"));
show("own context:", await load("export const object = { a: seed }; export const array = [seed];", undefined, {
  context: vm.createContext({ seed: 3 }),
}));
const main: any = await load("export const object = {}; export const array = []; export const g = globalThis;");
console.log(Object.getPrototypeOf(main.namespace.object) === Object.prototype, main.namespace.array instanceof Array, main.namespace.g === globalThis);
show("semicolons:", await load("export const text = 'a;b'; export const f = 1\nfor (let i = 0; i < 2; i++) { text.length; }\nexport let last = `x\n;y`;"));
show("several:", await load("export const a = 1, b = 2; export const { c, d: [e] } = { c: 3, d: [4] };"));
show("list:", await load("const x = 1; let y = 2; export { x, y as z };"));
const forms: any = await load("export default class { m() { return 1; } } export function f() { return 2; } export class C { n() { return 3; } }");
console.log(new forms.namespace.default().m(), forms.namespace.f(), new forms.namespace.C().n());
show("default:", await load("export default { a: 1 };"));
show("default expression:", await load("export default 1 + 2"));
show("this:", await load("export const t = this === undefined;"));

const dependency = () => new vm.SyntheticModule(["default", "x"], function (this: any) {
  this.setExport("default", "D");
  this.setExport("x", 9);
});
const dep = dependency();
show("import forms:", await load('import d, { x as y } from "dep"; import * as ns from "dep"; export const all = [d, y, ns.x];', () => dep));
show("re-exports:", await load('export { x as again, default } from "dep"; export * from "dep"; export * as inner from "dep";', () => dep));

const list = [new vm.SourceTextModule("export const v = 1")];
await list[0].link(() => {});
await list[0].evaluate();
console.log(list[0].status, (list[0].namespace as any).v);
const holder = { module: new vm.SyntheticModule(["k"], function (this: any) { this.setExport("k", 5); }) as any };
await holder.module.link(() => {});
await holder.module.evaluate();
console.log(holder.module.status, holder.module.namespace.k);
let later: any;
later = new vm.SourceTextModule("export const w = 2");
console.log(typeof later.link, later.dependencySpecifiers.length);
