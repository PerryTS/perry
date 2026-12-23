// @ts-nocheck
import { A, swapA } from "./cyc_a.ts";
export class B { who() { return "b"; } }
export class B2 { who() { return "b2"; } }
export const swapB = () => { B = B2; };
export const seeA = () => new A().who();
export const both = () => { swapA(); return new A().who(); };
