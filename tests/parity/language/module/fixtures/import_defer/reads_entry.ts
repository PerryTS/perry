import defer * as entry from "../../import-defer-while-evaluating.ts";
import defer * as above from "./above.ts";
import { read } from "./read.ts";
read("entry", () => (entry as any).value);
read("above", () => (above as any).value);
export const value = 1;
