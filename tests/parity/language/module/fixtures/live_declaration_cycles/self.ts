// @ts-nocheck
import * as Self from "./self.ts";
import { f as me, default as kk } from "./self.ts";
console.log("self top", typeof Self.f, typeof me, me(), Self.f(), typeof kk, kk());
export function f() { return "f"; }
export default function k() { return "k"; }
f = (() => "g") as any;
k = (() => "k2") as any;
console.log("self after", Self.f(), me(), me === Self.f, kk(), Self.default());
