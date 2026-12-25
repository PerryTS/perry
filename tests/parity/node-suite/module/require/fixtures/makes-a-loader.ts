import * as modules from "node:module";
export const make = (url: string): any => (modules as any)["createRequire"](url);
