export const log: string[] = [];
export const t = (n: string) => { log.push(n); return n; };
export class B { b = t("b"); #p = 1; constructor(m: any = 0) { t("B" + m); if (m === 1) return this; } p() { return this.#p; } }
export class D extends B { d = t("d"); constructor(m: any, r: any = 0) { t("preD"); super(m); t("D"); if (r === 1) return this; } }
export class E extends D { e = t("e"); }
export class F extends E { f = t("f"); constructor(m: any, r: any) { t("preF"); super(m, r); t("F"); } }
export class G extends D { #g = 2; f = t("f"); constructor(...a: any[]) { super(...(a as [any])); t("G"); } g() { return this.#g; } }
export class H extends B { h = t("h"); }
export class I extends H { i = t("i"); constructor(m: any) { t("preI"); super(m); t("I"); } }
