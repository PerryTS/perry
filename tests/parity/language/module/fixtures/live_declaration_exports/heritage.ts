// @ts-nocheck
export class Ev { who() { return "ev"; } }
export class Ot { constructor() { this.o = 1; } who() { return "ot"; } }
Ev = Ot;
