// A write while `process.env` names another object stays in that object, also
// in a program of several modules.
import { label } from "./fixtures/label.ts";

const saved = process.env;
process.env = { ...saved };
process.env.ONLY_IN_COPY = "x";
console.log(label("copy"), process.env.ONLY_IN_COPY);
process.env = saved;
console.log(label("restored"), process.env.ONLY_IN_COPY, "ONLY_IN_COPY" in saved);

function replace() {
  process.env = { ...saved };
}
replace();
process.env.ONLY_IN_SECOND = "y";
process.env = saved;
console.log(label("function"), process.env.ONLY_IN_SECOND);
