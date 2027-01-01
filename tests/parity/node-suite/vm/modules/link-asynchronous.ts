// parity-node-argv: --experimental-vm-modules --no-warnings
// parity-env: PERRY_EXPERIMENTAL_VM_MODULES=1
import * as vm from "node:vm";

const attempt = async (label: string, run: () => any) => {
  try {
    console.log(label, "resolved", await run());
  } catch (error: any) {
    console.log(label, error?.name, error?.code ?? "-", error?.message);
  }
};
const text = (source: string, identifier = "m") => new vm.SourceTextModule(source, { identifier });
const imports = () => text('import { a } from "dep"; export const b = a;', "importer");

const slow = imports();
const linking = slow.link(async (specifier: string) => {
  await new Promise((resolve) => setTimeout(resolve, 5));
  return text("export const a = 7;", specifier);
});
console.log("while linking:", slow.status, linking instanceof Promise);
await attempt("second link while linking:", () => slow.link(() => {}));
await linking;
console.log("linked:", slow.status);
await attempt("second link:", () => slow.link(() => {}));
await attempt("evaluate:", () => slow.evaluate());
console.log("evaluated:", slow.status, (slow.namespace as any).b);
await attempt("link after evaluation:", () => slow.link(() => {}));

for (const [label, linker] of [
  ["undefined", () => undefined],
  ["number", () => 5],
  ["plain object", () => ({ status: "linked" })],
  ["rejects", async () => { throw new RangeError("no such module"); }],
  ["throws", () => { throw new RangeError("no such module"); }],
  ["other context", () => new vm.SourceTextModule("", { context: vm.createContext({}) })],
  ["missing export", () => text("export const c = 1;", "dep")],
] as [string, any][]) {
  const module = imports();
  await attempt(`linker ${label}:`, () => module.link(linker));
  console.log("  status:", module.status);
}
await attempt("no linker:", () => (imports() as any).link());

const never = imports();
let settled = false;
never.link(() => new Promise(() => {})).then(() => (settled = true), () => (settled = true));
await new Promise((resolve) => setTimeout(resolve, 5));
console.log("never answers:", never.status, settled);
await attempt("evaluate unlinked:", () => imports().evaluate());

// An import cycle links and evaluates every module of it.
const cycle: Record<string, any> = {
  a: text('import { fromB } from "b"; export function fromA() { return "a"; } export const viaB = fromB();', "a"),
  b: text('import { fromA } from "a"; export function fromB() { return "b" + fromA(); }', "b"),
};
const asked: string[] = [];
await cycle.a.link((specifier: string, parent: any) => {
  asked.push(`${parent.identifier}->${specifier}`);
  return cycle[specifier];
});
console.log("cycle:", asked.join(), cycle.a.status, cycle.b.status);
await cycle.a.evaluate();
console.log("cycle:", cycle.a.status, cycle.b.status, cycle.a.namespace.viaB);
