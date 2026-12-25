// A stack line names a class as it is written, also when the name is used outside of the class's scope or by several classes.
declare var Shape: any;
const names = (stack: string) => stack.split("\n").map((line) => /at ((?:new |get |set )?(?:Shape|total)[^ ]*)/.exec(line)?.[1]).filter(Boolean).slice(0, 2).join(" < ");
const show = (label: string, run: () => unknown) => { try { console.log(label, run()); } catch (e) { console.log(label, (e as Error).message, "|", names(String((e as Error).stack))); } };
function first() {
  class Shape {
    constructor(fail: boolean) { if (fail) throw new Error("first " + new.target.name); }
    area(depth: number): number { if (depth > 0) return this.area(depth - 1) + depth; throw new Error("first area"); }
    static count(depth: number): number { if (depth > 0) return Shape.count(depth - 1) + depth; throw new Error("first count"); }
    get total(): number { throw new Error("first total"); }
  }
  show("new", () => new Shape(true)); show("method", () => new Shape(false).area(4)); show("static", () => Shape.count(4)); show("getter", () => new Shape(false).total);
  return Shape;
}
function second() {
  class Shape {
    constructor(fail: boolean) { if (fail) throw new Error("second " + new.target.name); }
    area(depth: number): number { if (depth > 0) return this.area(depth - 1) + depth; throw new Error("second area"); }
    static count(depth: number): number { if (depth > 0) return Shape.count(depth - 1) + depth; throw new Error("second count"); }
    get total(): number { throw new Error("second total"); }
  }
  show("new", () => new Shape(true)); show("method", () => new Shape(false).area(4)); show("static", () => Shape.count(4)); show("getter", () => new Shape(false).total);
  return Shape;
}
console.log(first().name, second().name, typeof Shape);
{ class Shape { constructor() { throw new Error("block"); } } show("new", () => new Shape()); }
