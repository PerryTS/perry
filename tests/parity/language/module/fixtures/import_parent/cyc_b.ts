// @ts-nocheck
import { IpCy } from "./cyc_a.ts";
const make = () => {
  try {
    class NdEarly extends IpCy { constructor() { super(); this.isNode = true; } }
    return new NdEarly().who();
  } catch (e) {
    return e.constructor.name;
  }
};
// The heritage is read before cyc_a declared the class: it throws.
export const early = make();
// Defined once cyc_a ran: the same binding holds the class.
export const late = () => {
  class NdLate extends IpCy { constructor() { super(); this.isNode = true; } }
  const n = new NdLate();
  return n.who() + ":" + String(n.isNode);
};
