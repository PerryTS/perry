// getSystemErrorMap() returns a Map the runtime made: a member read through
// Map.prototype works in a program that never names Map.
import { getSystemErrorMap } from "node:util";

const map: any = getSystemErrorMap();
// libuv gives an error its own number on Windows, which has no errno.
const ENOENT = process.platform === "win32" ? -4058 : -2;
const attempt = (f: () => any): string => {
  try {
    return String(f());
  } catch (e: any) {
    return e.message;
  }
};
console.log("has:", attempt(() => map.has(ENOENT)), attempt(() => map.get(ENOENT)[0]));
console.log("missing:", attempt(() => map.nope()));
console.log("inherited:", attempt(() => map.toString()), attempt(() => map.hasOwnProperty("x")));
console.log("getter:", attempt(() => map.size()));
