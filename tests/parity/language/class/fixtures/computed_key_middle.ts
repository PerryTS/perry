import { ImportedBase } from "./computed_key_base.ts";
export class Middle extends ImportedBase { m = 10; mid() { return this.m + this.b; } }
