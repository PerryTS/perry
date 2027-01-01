import { EventEmitter } from "node:events";

export class Base {
  static made() { return "made"; }
  base() { return "base"; }
}
export class EmitterBase extends EventEmitter {
  constructor(name) { super(); this.name = name; }
}
export const mixin = (Parent) => class extends Parent {
  mixed() { return "mixed"; }
};
