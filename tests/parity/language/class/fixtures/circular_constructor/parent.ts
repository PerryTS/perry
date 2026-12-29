import { Own, Below, Bare, Far, Returns, NoCtor } from "./child.ts";
export const log: string[] = [];
export function t(n: string, v?: any) { log.push(n); return v; }
export class Parent {
  p = t("p", "p"); #q = t("#q", 3); a: any; constructor(a?: any) { t("Parent"); this.a = a; } q() { return this.#q; }
  make() { return new Own(1); } makeBelow() { return new Below(1); } static make() { return new Own(2); }
}
export class Middle extends Parent { m = t("m", 4); }
export class User { own() { return new Own(3); } below() { return new Below(3); } }
export const arrows = { own: () => new Own(4), below: () => new Below(4), bare: () => new Bare(4), far: () => new Far(4), returns: () => new Returns(4), noCtor: () => new NoCtor(4) };
export function own() { return new Own(5); }
export function kept() { const o = new Own(6); return o.a + o.c + o.z + o.o(); }
export function localBelow() { class L extends Own { l = t("l", 5); } const o = new L(7); return o; }
export function localCtor() { class L extends Own { l = t("l", 5); constructor() { t("preL"); super(8); t("L"); } } return new L(); }
export function localTwo() { class L extends Below { l = t("l", 5); constructor() { super(8); } } class K extends L { k = t("k", 5); constructor() { super(); } } return new K(); }
