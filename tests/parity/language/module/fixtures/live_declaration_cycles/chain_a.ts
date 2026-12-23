// @ts-nocheck
import "./chain_c.ts";
export function f() { return "f"; }
export function h() { return "h"; }
console.log("chain a body", typeof f, typeof h);
f = (() => "f2") as any;
h = 7 as any;
