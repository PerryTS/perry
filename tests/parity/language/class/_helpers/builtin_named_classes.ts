export class Map<K, V> { m: any = {}; n = 0; get(k: K): any { return "g" + k + this.n; } set(k: K, v: V) { this.n++; return "s"; } has(k: K) { return "h"; } get size() { return "sz"; } keys() { return "keys"; } forEach(f: any) { return "fe"; } delete(k: K) { return "d"; } clear() { return "c"; } }
export class Set<T> { add(v: T) { return "a" + v; } has(v: T) { return "h"; } get size() { return "sz"; } values() { return "vals"; } delete(v: T) { return "d"; } }
export class Promise<T> { v: any; constructor(v?: any) { this.v = v; } then(f: any) { return "then" + this.v; } catch() { return "catch"; } finally() { return "fin"; } }
export class Date { time = 3; getTime() { return "t" + this.time; } getFullYear() { return "y"; } toLocaleString() { return "ls"; } toISOString() { return "iso"; } valueOf() { return "vo"; } }
export class URLSearchParams { size = "usz"; get(k: string) { return "q" + k; } has() { return "h"; } forEach() { return "fe"; } }
export class URL { pathname = "p"; searchParams: any = { get: () => "sp", size: "ss" }; toString() { return "url"; } toJSON() { return "uj"; } }
export class RegExp { lastIndex = "li"; source = "src"; flags = "fl"; test(s: any) { return "t"; } exec(s: any) { return "e"; } }
export class WeakRef<T> { deref() { return "dr"; } }
export class TextDecoder { decode(x?: any) { return "dec"; } encoding = "enc"; }
export class TextEncoder { encode(x?: any) { return "enc"; } }
export class Error { message = "mm"; stack = "st"; }
