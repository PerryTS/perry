// Shrink-then-grow shapes that bring the length back to a proof's verified_len through
// a path other than an index store (length = n, unshift, defineProperty, Reflect, fill).
type R = { v: number };
function rd(a: R[]): number { let s = 0; for (let i = 0; i < a.length; i++) { s += a[i].v; } return s; }
function w_poplen(): string { const a: R[] = []; for (let i = 0; i < 8; i++) a.push({ v: i + 1 }); let s = rd(a); a.pop(); a.length = 8; s += rd(a); return String(s); }
function w_len5set7(): string { const a: R[] = []; for (let i = 0; i < 8; i++) a.push({ v: i + 1 }); let s = rd(a); a.length = 5; (a as any)[7] = { v: 1 }; s += rd(a); return String(s); }
function w_splicelen(): string { const a: R[] = []; for (let i = 0; i < 8; i++) a.push({ v: i + 1 }); let s = rd(a); a.splice(2, 1); a.length = 8; s += rd(a); return String(s); }
function w_shiftlen(): string { const a: R[] = []; for (let i = 0; i < 8; i++) a.push({ v: i + 1 }); let s = rd(a); a.shift(); a.length = 8; s += rd(a); return String(s); }
function w_unshift(): string { const a: R[] = []; for (let i = 0; i < 8; i++) a.push({ v: i + 1 }); let s = rd(a); a.pop(); a.unshift(7 as any); s += rd(a); return String(s); }
function w_define(): string { const a: R[] = []; for (let i = 0; i < 8; i++) a.push({ v: i + 1 }); let s = rd(a); a.pop(); Object.defineProperty(a, 7, { value: 3, writable: true, enumerable: true, configurable: true }); s += rd(a); return String(s); }
function w_reflect(): string { const a: R[] = []; for (let i = 0; i < 8; i++) a.push({ v: i + 1 }); let s = rd(a); a.pop(); Reflect.set(a, 7, 4); s += rd(a); return String(s); }
function w_del(): string { const a: R[] = []; for (let i = 0; i < 8; i++) a.push({ v: i + 1 }); let s = rd(a); delete (a as any)[7]; s += rd(a); return String(s); }
function w_fill(): string { const a: R[] = []; for (let i = 0; i < 8; i++) a.push({ v: i + 1 }); let s = rd(a); a.pop(); a.length = 8; a.fill(2 as any, 7); s += rd(a); return String(s); }
function w_len58(): string { const a: R[] = []; for (let i = 0; i < 8; i++) a.push({ v: i + 1 }); let s = rd(a); a.length = 5; a.length = 8; s += rd(a); return String(s); }
try { console.log(w_poplen()); } catch (e) { console.log((e as Error).name); }
try { console.log(w_len5set7()); } catch (e) { console.log((e as Error).name); }
try { console.log(w_splicelen()); } catch (e) { console.log((e as Error).name); }
try { console.log(w_shiftlen()); } catch (e) { console.log((e as Error).name); }
try { console.log(w_unshift()); } catch (e) { console.log((e as Error).name); }
try { console.log(w_define()); } catch (e) { console.log((e as Error).name); }
try { console.log(w_reflect()); } catch (e) { console.log((e as Error).name); }
try { console.log(w_del()); } catch (e) { console.log((e as Error).name); }
try { console.log(w_fill()); } catch (e) { console.log((e as Error).name); }
try { console.log(w_len58()); } catch (e) { console.log((e as Error).name); }
