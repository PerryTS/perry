// helper of ../undefined_return.ts: callees whose declared return type does not hold
const box: any[] = ["7", undefined];
export function xn(k: any): number { if (k === "a") return 1; }
export function xs(i: any): number { for (let j = 0; j < 1; j++) if (i > 90) return 1; return box[i]; }
export function st(i: any): string { for (let j = 0; j < 1; j++) if (i > 90) return "q"; return box[i]; }
export const ar = (k: any): number => { if (k === "a") return 1; };
export class K {
  static s(k: any): number { if (k === "a") return 1; }
  static t(k: any): string { if (k === "a") return "x"; }
  m(i: any): number { for (let j = 0; j < 1; j++) if (i > 90) return 1; return box[i]; }
  get g(): number { return box[0]; }
}
