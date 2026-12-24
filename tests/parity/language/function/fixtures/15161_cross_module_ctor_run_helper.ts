// Function constructors no `new` of this module constructs.
export function Far(this: any, a: any, b: any) { this.x = a; this.y = this.z = b; this.w = 0; }
export const Expr = function (this: any, a: any) { this.p = a; this.q = a.v; this.r = 3; } as any;
export default function (this: any, t: () => any) { this.a = 1; this.b = t(); this.c = 3; }
export const ns: any = {};
ns.Member = function (this: any, a: any) { this.m = a; this.n = this.m; this.o = "o"; };
export function reset(this: any) { this.x = 1; this.y = 2; this.z = 3; return this; }
