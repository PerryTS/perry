import { Parent, Middle, t } from "./parent.ts";
export class Own extends Parent { c = t("c", 1); #o = t("#o", 2); z: any; constructor(a: any) { t("preOwn"); super(a); t("Own"); this.z = 9; } o() { return this.#o; } }
export class Below extends Own { d = t("d", 6); }
export class Bare extends Own { }
export class Far extends Middle { f = t("f", 8); constructor(...a: any[]) { super(...(a as [any])); t("Far"); } }
export class Returns extends Parent { constructor(a: any) { super(a); return { other: a } as any; } }
export class NoCtor extends Parent { n = t("n", 7); }
