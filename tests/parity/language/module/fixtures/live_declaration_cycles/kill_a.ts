// @ts-nocheck
import "./kill_b.ts";
export function f() { return "f"; }
export function kill() { f = null as any; }
export function read() { return typeof f; }
console.log("kill a body", typeof f, read());
try { console.log("kill a call", f()); } catch (e: any) { console.log("kill a call threw", e.constructor.name); }
