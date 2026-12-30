import { note } from "./note.mjs";
export const x = 1;
export let y = 2;
import("./self.mjs").then((m) => {
  note("self", typeof m, m.x, m.y, m.z, m.renamed, m.default.d, m.K.name, m.f(), Object.keys(m).join());
  note("self prototype", Object.getPrototypeOf(m) === null);
});
y = 20;
const hidden = 5;
export { hidden as renamed };
export const z = 3;
export class K {}
export function f() { return y; }
export default { d: 4 };
