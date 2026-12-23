// @ts-nocheck
export class Ev { who() { return "ev"; } }
export class Ot { who() { return "ot"; } }
export function fn() { return "fn"; }
export let lt = "lt0";
export function swap() { Ev = Ot; fn = () => "fn2"; lt = "lt1"; }
export const peek = () => [new Ev().who(), fn(), lt].join(",");
