import { Base, Implicit } from "./streams.ts";
export { Base as Again, default as DefaultAgain } from "./streams.ts";

export class Far extends Base { far: string; constructor(t: string) { super("far " + t); this.far = this.base + "."; } }
export class FarImplicit extends Implicit { fi: string; constructor(o: any) { super(o); this.fi = "fi"; } }
