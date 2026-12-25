// `require` of an ES module without a default export returns its namespace.
// Each function called through it stores a string where a number was.
import { box } from "./fixtures/require_esm/box.ts";
import tool from "./fixtures/require_esm/tool.cjs";

const show = (what: string) => {
  console.log(what, box.get() + 1, typeof box.v);
  box.v = 1;
};
console.log(tool.named({ k: "found" }));
show("named");
console.log(tool.star({ k: "star" }));
show("export *");
console.log(tool.destructured({ k: "late" }));
show("destructured");
console.log(tool.keys());
console.log(tool.json());
show("json");
console.log(tool.cycle({ k: "cycle" }));
show("cycle");
