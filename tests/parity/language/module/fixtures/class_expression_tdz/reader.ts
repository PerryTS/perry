import { Box, makeBox } from "./owner.ts";
function p(label: string, f: () => unknown): void {
  try { console.log(label, "value", String(f())); } catch (e) { console.log(label, (e as Error).name); }
}
export function reads(when: string): void {
  p(when + " new", () => new Box().x);
  p(when + " static field", () => Box.count);
  p(when + " instanceof", () => ({}) instanceof Box);
  p(when + " exported function", () => makeBox().x);
}
reads("early");
