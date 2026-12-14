// Evaluates before cyc_a's body: every read of C here is in its dead zone.
import * as nsA from "./cyc_a.ts";
import { C, makeC } from "./cyc_a.ts";
const reads: [string, () => unknown][] = [
  ["namespace", () => typeof (nsA as any).C],
  ["named", () => typeof C],
  ["new", () => new C()],
  ["static", () => C.tag],
  ["exported function", () => makeC()],
];
for (const [k, f] of reads) {
  try {
    console.log(k, f());
  } catch (e: any) {
    console.log(k, e.constructor.name + ": " + e.message);
  }
}
