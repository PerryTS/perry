// Module globals that are function objects: under CTEVAL their module is
// imaged, and each closure's info word must name its body in this binary.
import { cached, flag, pick, same, label } from "./fixtures/closures.ts";
const box = cached(() => ({ keys: ["a", "b"] }));
console.log(typeof box(), JSON.stringify(box()), flag(), pick(2, 3), pick.length);
console.log(same(21), label(), typeof same, same.name);
