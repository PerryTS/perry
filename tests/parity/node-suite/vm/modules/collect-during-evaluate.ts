// parity-node-argv: --experimental-vm-modules --no-warnings
// parity-env: PERRY_EXPERIMENTAL_VM_MODULES=1
import * as vm from "node:vm";

// A module object survives a collection while its own code or its linker runs.
const work = () => {
  let last: any[] = [];
  for (let i = 0; i < 300000; i++) last = [i, last.length];
  return last.length;
};
const context = vm.createContext({ work });
const source = new vm.SourceTextModule("export const value = work();", {
  context,
});
await source.link(() => {
  throw new Error("unexpected link");
});
await source.evaluate();
console.log(source.status, (source.namespace as any).value);

const synthetic = new vm.SyntheticModule(
  ["value"],
  () => {
    console.log("callback", work());
  },
  { context },
);
await synthetic.link(() => {
  throw new Error("unexpected link");
});
await synthetic.evaluate();
console.log(synthetic.status);

const linked = new vm.SourceTextModule(
  'import "one"; import "two"; export const value = 3;',
  { context },
);
const asked: string[] = [];
await linked.link((specifier: string) => {
  asked.push(specifier + work());
  return synthetic;
});
await linked.evaluate();
console.log(linked.status, asked.join(), (linked.namespace as any).value);
