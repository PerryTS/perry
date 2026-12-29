import { inspect } from "node:util";

// The options object has a place for an option the program did not write.
const value = { b: "text", a: { b: { c: { d: 1 } } } };
function options(isWritten: boolean): any {
  const result: any = {};
  if (isWritten) result.colors = true;
  if (isWritten) result.sorted = true;
  if (isWritten) result.compact = false;
  if (isWritten) result.showHidden = true;
  if (isWritten) result.depth = 0;
  return result;
}
console.log(inspect(value, options(false)));
console.log(JSON.stringify(inspect(value, options(true))));
console.dir(value, options(false));

const direct: any = {};
if (value.b === "other") direct.colors = true;
console.log(JSON.stringify(inspect(value, direct)));

const customInspect: any = {};
if (value.b === "other") customInspect.customInspect = false;
console.log(inspect({ [inspect.custom]: () => "hook" }, customInspect));
