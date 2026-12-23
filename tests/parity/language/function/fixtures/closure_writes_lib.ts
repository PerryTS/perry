export function tally(xs: any[]): number { let n = 0; xs.forEach(() => { n++; }); return n; }
export function lastOf(xs: any[]): any { let v: any = 0; xs.forEach((x) => { v = x; }); return v; }
export function countG<T>(xs: T[]): number { let n = 0; xs.forEach(() => { n++; }); return n; }
export const lastArrow = (xs: any[]): any => { let v: any = 0; xs.forEach((x) => { v = x; }); return v; };
export function bump(n: number): number { const f = () => { n += 5; }; f(); return n; }
export class Box { v: any = 0; fill(xs: any[]): any { let k: any = 0; xs.forEach((x) => { k = x; this.v = x; }); return k; } }
