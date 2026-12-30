import { note } from "./note.mjs";
import { base } from "./lazy_dep.mjs";
export { Base } from "./lazy_dep.mjs";
export * from "./lazy_dep.mjs";
export const x = base + 1;
import("./lazy.mjs").then((m) => note("lazy", typeof m, m.x, m.base, m.make().b, new m.Base().b, Object.keys(m).join()));
