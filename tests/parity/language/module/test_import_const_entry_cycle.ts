// R-IMPORT-CONST: the entry module can be the importer on the cycle.
import { ENTRY_KEY } from "./fixtures/import_const/entry_cycle.ts";
export function readEntryKey(): string { return ENTRY_KEY; }
console.log("entry", readEntryKey());
