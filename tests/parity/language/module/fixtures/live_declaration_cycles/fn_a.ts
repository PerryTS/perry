// @ts-nocheck
import { peek } from "./fn_b.ts";
export function f() { return "f"; }
export async function af() { return "af"; }
export function* gf() { yield 1; }
export default function df() { return "df"; }
function r() { return "r"; }
export { r as renamed };
console.log("a body", typeof f, peek());
f = null as any; af = 1 as any; gf = "g" as any; df = undefined as any; r = (() => "r2") as any;
console.log("a after", typeof f, peek());
