import { late } from "./cyc3_c.ts";
try { console.log("cyc3_b", late()); } catch (e) { console.log("cyc3_b", (e as Error).name); }
