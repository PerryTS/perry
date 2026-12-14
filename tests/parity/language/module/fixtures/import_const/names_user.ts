import { ARGS, CONT, LIMIT } from "./keys.ts";
export function look(self: any): any { return [self[ARGS], self[CONT].cache, globalThis.Number.isInteger(LIMIT)].join(); }
export function make(require: any): any { return require(ARGS); }
export class Plain {
  kind(): string { return this.constructor.name + CONT; }
  static count(n: number): boolean { return Reflect.ownKeys([n]).length < LIMIT; }
}
