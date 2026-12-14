// Imports bar_b first, so bar_b's body runs before C's declaration.
import "./bar_b.ts";
export class C {
  static tag = "C";
}
