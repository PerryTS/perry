// getSystemErrorMap() returns a Map the runtime made: a member read through
// Map.prototype works in a program that never names Map.
import { getSystemErrorMap } from "node:util";

const map: any = getSystemErrorMap();
const attempt = (f: () => any): string => {
  try {
    return String(f());
  } catch (e: any) {
    return e.message;
  }
};
console.log("has:", attempt(() => map.has(-2)), attempt(() => map.get(-2)[0]));
console.log("missing:", attempt(() => map.nope()));
console.log("inherited:", attempt(() => map.toString()), attempt(() => map.hasOwnProperty("x")));
console.log("getter:", attempt(() => map.size()));
