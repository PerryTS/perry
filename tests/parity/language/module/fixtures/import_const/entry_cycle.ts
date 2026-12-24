import { readEntryKey } from "../../import-const-entry-cycle.ts";
try { console.log("early", readEntryKey()); } catch (e) { console.log("early", (e as Error).name); }
export const ENTRY_KEY = "entry key";
