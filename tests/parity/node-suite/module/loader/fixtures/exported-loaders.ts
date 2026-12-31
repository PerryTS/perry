// Every loader here is called in the importing file, which holds the names.
import { createRequire } from "node:module";

export const builtin: any = process.getBuiltinModule;
export const required: any = createRequire(import.meta.url);
export function load(name: string): any {
  return createRequire(import.meta.url)(name);
}
export class Loader {
  require = createRequire(import.meta.url);
  get(name: string): any {
    return this.require(name);
  }
}
export const imported = async (name: string): Promise<any> => await import(name);
