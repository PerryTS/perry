import * as self from "./cyc.mjs";
import * as main from "./cyc2.mjs";
export function who() { return [this === self, arguments.length] }
export function viaSelf() { return self.who(1, 2) }
export function viaOther() { return main.who(1, 2, 3) }
export const early = main.who(1);
