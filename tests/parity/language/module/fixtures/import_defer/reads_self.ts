import defer * as self from "./reads_self.ts";
import { read } from "./read.ts";
read("self", () => (self as any).value);
export const value = 1;
