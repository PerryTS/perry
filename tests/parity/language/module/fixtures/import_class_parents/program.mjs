import { Base, EmitterBase, mixin } from "./base.mjs";

export class Child extends Base { own() { return "own"; } }
export class EmitterChild extends EmitterBase {
  constructor(name) { super(name + "!"); }
}
export class Mixed extends mixin(Base) {}
export class MixedEmitter extends mixin(EmitterBase) {}
export const fromInside = [
  Object.getPrototypeOf(Child) === Base,
  typeof new Mixed().mixed,
  typeof new EmitterChild("x").on,
].join();
export default class extends Child {}
