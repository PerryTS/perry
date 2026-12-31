// parity-node-argv: --experimental-vm-modules --no-warnings
// parity-env: PERRY_EXPERIMENTAL_VM_MODULES=1
import * as vm from "node:vm";
import { inspect, types } from "node:util";

const text = (source: string, identifier: string) => new vm.SourceTextModule(source, { identifier });
const attempt = async (label: string, run: () => any) => {
  try {
    console.log(label, await run());
  } catch (error: any) {
    console.log(label, error?.name, error?.code ?? "-", error?.message);
  }
};

// A namespace taken before the evaluation shows what the module exports now.
const counter = text(
  'export let count = 1; export function add() { count++ } export default 5; export * as inner from "inner"',
  "counter",
);
await counter.link(() => text("export let deep = 3; export function set(value) { deep = value }", "inner"));
const taken: any = counter.namespace;
console.log(typeof taken.add, types.isModuleNamespaceObject(taken));
await attempt("before evaluate:", () => taken.count);
console.log(inspect(taken));
await counter.evaluate();
taken.add();
console.log(taken.count, taken.default, taken.inner.deep, taken === counter.namespace);
taken.inner.set(8);
console.log(taken.inner.deep, taken);
console.log(Object.getOwnPropertyDescriptor(taken, "count"), Object.keys(taken).join());
console.log(Reflect.set(taken, "count", 9), Reflect.set(taken, "other", 9), taken.count);

const synthetic = new vm.SyntheticModule(["value"], function (this: any) {
  this.setExport("value", 1);
});
const held: any = synthetic.namespace;
await synthetic.link((() => {}) as any);
await synthetic.evaluate();
synthetic.setExport("value", { now: 2 });
console.log(held.value, held);

// An import cycle fails as one; a module outside of it keeps its result.
const sources: Record<string, string> = {
  a: 'import "b"; import "c"; export const y = 1',
  b: 'import "a"; import "leaf"',
  c: 'import "b"; throw new Error("C")',
  leaf: "export const l = 1",
};
const cycle: Record<string, any> = {};
for (const name of Object.keys(sources)) cycle[name] = text(sources[name], name);
await cycle.a.link((name: string) => cycle[name]);
for (const name of ["a", "b", "leaf"]) await attempt(`evaluate ${name}:`, () => cycle[name].evaluate());
console.log(Object.keys(cycle).map((name) => `${name}:${cycle[name].status}`).join());

// Two roots that link at the same time share a module.
const importer = (name: string) => text('import { shared } from "shared"; export const own = shared;', name);
for (const source of ["export const shared = 7;", 'import { z } from "late"; export const shared = z;']) {
  const shared = text(source, "shared");
  const roots = [importer("first"), importer("second")];
  const linker = async (name: string) => (name === "shared" ? shared : text("export const z = 1", name));
  const results: any[] = await Promise.allSettled(roots.map((root) => root.link(linker)));
  console.log(results.map((result) => result.reason?.message ?? "linked").join(), roots.map((root) => root.status).join());
  await attempt("first root:", async () => {
    await roots[0].evaluate();
    return (roots[0].namespace as any).own + " " + shared.status;
  });
}
