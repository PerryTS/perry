import { note } from "./note.mjs";
export const base = 1;
export class Base { b = 8; }
export function make() { return new Base(); }
import("./lazy.mjs").then((m) => note("lazy from dependency", typeof m, m.x));
