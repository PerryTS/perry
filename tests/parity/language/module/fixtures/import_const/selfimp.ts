import { SELF as own } from "./selfimp.ts";
function read(): string { return own; }
try { console.log("self", read()); } catch (e) { console.log("self", (e as Error).name); }
export const SELF = "self";
console.log("self", read());
