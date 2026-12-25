// `new` over a named import constructs the export the import holds, which a
// store on the module object changes only at syncBuiltinESMExports().
import vm, { Script } from "node:vm";
import { syncBuiltinESMExports } from "node:module";

const original = vm.Script;
(vm as any).Script = class {
  runInThisContext = () => "replacement";
};
console.log(new Script("1 + 1").runInThisContext(), new vm.Script("1").runInThisContext());
syncBuiltinESMExports();
console.log(new Script("1 + 1").runInThisContext());
(vm as any).Script = original;
syncBuiltinESMExports();
console.log(new Script("1 + 1").runInThisContext());
