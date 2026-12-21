import { KEY, NOTHING } from "./import_const_key.ts";
export function read(o: any): any { return [KEY, o[KEY], NOTHING === undefined]; }
