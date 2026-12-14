import { readEntryKey } from "../../test_import_const_entry_cycle.ts";
try { console.log("early", readEntryKey()); } catch (e) { console.log("early", (e as Error).name); }
export const ENTRY_KEY = "entry key";
