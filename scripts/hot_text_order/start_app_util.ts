// Utilities an application sets up at start: events, URLs, hashing and
// random ids, timing, text encoding.
import { EventEmitter } from "node:events";
import { createHash, randomBytes } from "node:crypto";
import { performance } from "node:perf_hooks";

export const bus = new EventEmitter();
export const startedAt = performance.now();
export function newId(): string { return randomBytes(6).toString("hex"); }
export function digest(text: string): string { return createHash("sha256").update(text).digest("hex").slice(0, 12); }
export function endpoint(base: string, path: string): string { const u = new URL(path, base); u.searchParams.set("v", "1"); return u.toString(); }
export const encoder = new TextEncoder();
export function clamp(n: number, lo: number, hi: number): number { return Math.min(hi, Math.max(lo, Math.round(n))); }
export class HttpError extends Error { constructor(readonly status: number, message: string) { super(message); this.name = "HttpError"; } }
export const hasFetch = typeof fetch === "function";
