import { Root, Reads } from "./classes.ts";
export class Far extends Root {}
export class Farther extends Far { x: any; constructor(v: any) { super(v); this.x = v; } }
export class FarReads extends Reads {}
