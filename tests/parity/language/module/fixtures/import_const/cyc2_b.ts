import { KEY } from "./cyc2_a.ts";
export function early(): string { return KEY; }
try { console.log("cyc2_b", early()); } catch (e) { console.log("cyc2_b", (e as Error).name); }
