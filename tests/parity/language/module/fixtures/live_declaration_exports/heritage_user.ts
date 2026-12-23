import { Ev, Ot } from "./heritage.ts";
class Nd extends Ev { isNode: boolean; constructor() { super(); this.isNode = true; } }
export const run = () => { const n: any = new Nd(); return [n.who(), n.o, Object.getPrototypeOf(Nd) === Ot, n.isNode].join(" "); };
