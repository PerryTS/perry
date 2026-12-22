// @ts-nocheck
import D, { E, Q, U } from "./cls_a.ts";
import * as NS from "./cls_a.ts";
import { N, E as E2 } from "./cls_mid.ts";
const one = (read: () => any) => { try { return typeof read(); } catch (e: any) { return e.constructor.name; } };
export function probe() { return [one(() => E), one(() => D), one(() => Q), one(() => U), one(() => NS.E), one(() => NS.default), one(() => N.E), one(() => E2), one(() => new E()), one(() => new U())].join(","); }
console.log("class b top", probe());
setTimeout(() => console.log("class b late", probe()), 0);
