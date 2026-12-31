// net._normalizeArgs reads an argument list; a value that is no list has no
// arguments.
import * as net from "node:net";
const normalize = (net as any)._normalizeArgs;
for (const value of [2.5e-310, 1.3906711615670009e-309, 5, true, "", {}, []] as any[]) {
  console.log(String(value), JSON.stringify(normalize(value)));
}
console.log(JSON.stringify(normalize([80, "localhost"])));
