// @ts-nocheck
export class Ev { who() { return "ev"; } self() { return Ev; } }
export class Ot { who() { return "ot"; } }
export function fn() { return typeof fn === "function" && fn.length; }
export const first = new Ev();
Ev = Ot;
fn = (a, b) => "fn2";
export const made = () => new Ev().who();
