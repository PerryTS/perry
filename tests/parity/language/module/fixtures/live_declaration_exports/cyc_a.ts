// @ts-nocheck
import { B, swapB } from "./cyc_b.ts";
export class A { who() { return "a"; } }
export class A2 { who() { return "a2"; } }
export const swapA = () => { A = A2; };
export const seeB = () => new B().who();
export const both = () => { swapB(); return new B().who(); };
