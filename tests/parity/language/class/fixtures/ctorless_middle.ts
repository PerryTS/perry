import { Rest, Fields, Args } from "./ctorless_parents.ts";
export class RestField extends Rest { f = 1; }
export class RestField2 extends RestField { g = this.f + 1; }
export class RestEmpty extends Rest {}
export class FieldsField extends Fields { nf = 1; }
export class FieldsEmpty extends Fields {}
export class ArgsEmpty extends Args {}
