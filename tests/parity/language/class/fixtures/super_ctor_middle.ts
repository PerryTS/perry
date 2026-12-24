import { RestDef, NT, Fwd } from "./super_ctor_effects.ts";
export class ImplicitMid extends RestDef { im = 1; }
export class ImplicitNT extends NT {}
export class ExplicitMid extends RestDef { constructor() { super("e", 1, 2); } }
export class FwdMid extends Fwd { constructor(...z: any[]) { super(...z); } }
