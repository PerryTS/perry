import { Base, derive } from "./owner.ts";
import * as owner from "./owner.ts";
function p(label: string, f: () => unknown): void {
  try { console.log(label, "value", String(f())); } catch (e) { console.log(label, (e as Error).name); }
}
export function derives(when: string): void {
  p(when + " declaration", () => { class D extends Base { y = 1; } const d = new D(); return d.x + d.y; });
  p(when + " expression", () => { const D = class extends Base {}; return new D().x; });
  p(when + " namespace member", () => { class D extends owner.Base {} return new D().x; });
  p(when + " exported function", () => derive());
}
derives("early");
