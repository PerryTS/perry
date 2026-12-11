import * as cyc from "./cyc.mjs";
import * as me from "./cyc2.mjs";
export function who() { return [this === me, arguments.length] }
export const back = () => cyc.who(1);
