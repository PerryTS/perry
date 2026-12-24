export class Readable { v = 7; own() { return "program" + this.v; } }
export class Base extends Readable { b = 1; }
export class Deep extends Base { c = 2; own() { return super.own() + "deep"; } }
