// Imports cyc_b first, so cyc_b's body runs before C's declaration.
import "./cyc_b.ts";
export class C {
  static tag = "C";
}
export function makeC() {
  return new C();
}
