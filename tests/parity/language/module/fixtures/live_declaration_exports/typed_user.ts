import { TypedEv, pick } from "./typed.ts";
export const mk = (): string => { const e = new TypedEv(); return e.who() + (e as any).n + pick(); };
export const sub = (): string => { class TypedNd extends TypedEv { isNode = true; } const n = new TypedNd(); return n.who() + (n as any).n + n.isNode; };
