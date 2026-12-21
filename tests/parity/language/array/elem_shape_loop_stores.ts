// Stores into a proven record array: in-range overwrites, loop stores and growth, a
// strided bulk fill over a part of the array or up to its length.
type R = { v: number };
function rd(a: R[]): number { let s = 0; for (let i = 0; i < a.length; i++) { s += a[i].v; } return s; }
function mk8(): R[] { const a: R[] = []; for (let i = 0; i < 8; i++) a.push({ v: i + 1 }); return a; }
function w_innum(): string { const a: R[] = []; for (let i = 0; i < 8; i++) a.push({ v: i + 1 }); let s = rd(a); (a as any)[3] = 9; s += rd(a); return String(s); }
function w_inobj(): string { const a: R[] = []; for (let i = 0; i < 8; i++) a.push({ v: i + 1 }); let s = rd(a); const o: any = { x: 5, v: 2 }; a[3] = o; s += rd(a); return String(s); }
function w_loopnum(): string { const a: R[] = []; for (let i = 0; i < 8; i++) a.push({ v: i + 1 }); let s = rd(a); for (let j = 4; j < a.length; j++) (a as any)[j] = j; s += rd(a); return String(s); }
function w_loopobj(): string { const a: R[] = []; for (let i = 0; i < 8; i++) a.push({ v: i + 1 }); let s = rd(a); for (let j = 4; j < a.length; j++) a[j] = { x: j, v: j } as any; s += rd(a); return String(s); }
function w_loopcopy(): string { const a: R[] = []; for (let i = 0; i < 8; i++) a.push({ v: i + 1 }); let s = rd(a); const b: any[] = [1, 2, 3, 4, 5, 6, 7, 8]; for (let j = 4; j < a.length; j++) (a as any)[j] = b[j]; s += rd(a); return String(s); }
function w_loopgrow(): string { const a: R[] = []; for (let i = 0; i < 8; i++) a.push({ v: i + 1 }); let s = rd(a); a.length = 4; for (let j = 4; j < 8; j++) (a as any)[j] = j; s += rd(a); return String(s); }
function w_looppush(): string { const a: R[] = []; for (let i = 0; i < 8; i++) a.push({ v: i + 1 }); let s = rd(a); a.length = 4; for (let j = 4; j < 8; j++) (a as any).push(j); s += rd(a); return String(s); }
function w_st2_true_all(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 0; i < 8; i += 2) b[i] = true; s += rd(a); return String(s); }
function w_st2_true_head(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 0; i < 4; i += 2) b[i] = true; s += rd(a); return String(s); }
function w_st2_true_tail(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 4; i < 8; i += 2) b[i] = true; s += rd(a); return String(s); }
function w_st2_null_all(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 0; i < 8; i += 2) b[i] = null; s += rd(a); return String(s); }
function w_st2_null_head(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 0; i < 4; i += 2) b[i] = null; s += rd(a); return String(s); }
function w_st2_null_tail(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 4; i < 8; i += 2) b[i] = null; s += rd(a); return String(s); }
function w_st2_undef_all(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 0; i < 8; i += 2) b[i] = undefined; s += rd(a); return String(s); }
function w_st2_undef_head(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 0; i < 4; i += 2) b[i] = undefined; s += rd(a); return String(s); }
function w_st2_undef_tail(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 4; i < 8; i += 2) b[i] = undefined; s += rd(a); return String(s); }
function w_st2_num_all(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 0; i < 8; i += 2) b[i] = 3.5; s += rd(a); return String(s); }
function w_st2_num_head(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 0; i < 4; i += 2) b[i] = 3.5; s += rd(a); return String(s); }
function w_st2_num_tail(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 4; i < 8; i += 2) b[i] = 3.5; s += rd(a); return String(s); }
function w_st2_str_all(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 0; i < 8; i += 2) b[i] = 's'; s += rd(a); return String(s); }
function w_st2_str_head(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 0; i < 4; i += 2) b[i] = 's'; s += rd(a); return String(s); }
function w_st2_str_tail(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 4; i < 8; i += 2) b[i] = 's'; s += rd(a); return String(s); }
function w_st3_true_all(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 0; i < 8; i += 3) b[i] = true; s += rd(a); return String(s); }
function w_st3_true_head(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 0; i < 4; i += 3) b[i] = true; s += rd(a); return String(s); }
function w_st3_true_tail(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 4; i < 8; i += 3) b[i] = true; s += rd(a); return String(s); }
function w_st3_null_all(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 0; i < 8; i += 3) b[i] = null; s += rd(a); return String(s); }
function w_st3_null_head(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 0; i < 4; i += 3) b[i] = null; s += rd(a); return String(s); }
function w_st3_null_tail(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 4; i < 8; i += 3) b[i] = null; s += rd(a); return String(s); }
function w_st3_undef_all(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 0; i < 8; i += 3) b[i] = undefined; s += rd(a); return String(s); }
function w_st3_undef_head(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 0; i < 4; i += 3) b[i] = undefined; s += rd(a); return String(s); }
function w_st3_undef_tail(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 4; i < 8; i += 3) b[i] = undefined; s += rd(a); return String(s); }
function w_st3_num_all(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 0; i < 8; i += 3) b[i] = 3.5; s += rd(a); return String(s); }
function w_st3_num_head(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 0; i < 4; i += 3) b[i] = 3.5; s += rd(a); return String(s); }
function w_st3_num_tail(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 4; i < 8; i += 3) b[i] = 3.5; s += rd(a); return String(s); }
function w_st3_str_all(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 0; i < 8; i += 3) b[i] = 's'; s += rd(a); return String(s); }
function w_st3_str_head(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 0; i < 4; i += 3) b[i] = 's'; s += rd(a); return String(s); }
function w_st3_str_tail(): string { const a = mk8(); let s = rd(a); const b = a as any[]; for (let i = 4; i < 8; i += 3) b[i] = 's'; s += rd(a); return String(s); }
function w_window(): string { const a = mk8(); let s = rd(a); const b = a as any[]; b.length = 4; for (let i = 0; i < 4; i++) b.push(i + 0.5); for (let i = 4; i < 8; i++) b[i] = b[i] * 2 + 1; s += rd(a); return String(s); }
try { console.log(w_innum()); } catch (e) { console.log((e as Error).name); }
try { console.log(w_inobj()); } catch (e) { console.log((e as Error).name); }
try { console.log(w_loopnum()); } catch (e) { console.log((e as Error).name); }
try { console.log(w_loopobj()); } catch (e) { console.log((e as Error).name); }
try { console.log(w_loopcopy()); } catch (e) { console.log((e as Error).name); }
try { console.log(w_loopgrow()); } catch (e) { console.log((e as Error).name); }
try { console.log(w_looppush()); } catch (e) { console.log((e as Error).name); }
try { console.log("w_st2_true_all", w_st2_true_all()); } catch (e) { console.log("w_st2_true_all", (e as Error).name); }
try { console.log("w_st2_true_head", w_st2_true_head()); } catch (e) { console.log("w_st2_true_head", (e as Error).name); }
try { console.log("w_st2_true_tail", w_st2_true_tail()); } catch (e) { console.log("w_st2_true_tail", (e as Error).name); }
try { console.log("w_st2_null_all", w_st2_null_all()); } catch (e) { console.log("w_st2_null_all", (e as Error).name); }
try { console.log("w_st2_null_head", w_st2_null_head()); } catch (e) { console.log("w_st2_null_head", (e as Error).name); }
try { console.log("w_st2_null_tail", w_st2_null_tail()); } catch (e) { console.log("w_st2_null_tail", (e as Error).name); }
try { console.log("w_st2_undef_all", w_st2_undef_all()); } catch (e) { console.log("w_st2_undef_all", (e as Error).name); }
try { console.log("w_st2_undef_head", w_st2_undef_head()); } catch (e) { console.log("w_st2_undef_head", (e as Error).name); }
try { console.log("w_st2_undef_tail", w_st2_undef_tail()); } catch (e) { console.log("w_st2_undef_tail", (e as Error).name); }
try { console.log("w_st2_num_all", w_st2_num_all()); } catch (e) { console.log("w_st2_num_all", (e as Error).name); }
try { console.log("w_st2_num_head", w_st2_num_head()); } catch (e) { console.log("w_st2_num_head", (e as Error).name); }
try { console.log("w_st2_num_tail", w_st2_num_tail()); } catch (e) { console.log("w_st2_num_tail", (e as Error).name); }
try { console.log("w_st2_str_all", w_st2_str_all()); } catch (e) { console.log("w_st2_str_all", (e as Error).name); }
try { console.log("w_st2_str_head", w_st2_str_head()); } catch (e) { console.log("w_st2_str_head", (e as Error).name); }
try { console.log("w_st2_str_tail", w_st2_str_tail()); } catch (e) { console.log("w_st2_str_tail", (e as Error).name); }
try { console.log("w_st3_true_all", w_st3_true_all()); } catch (e) { console.log("w_st3_true_all", (e as Error).name); }
try { console.log("w_st3_true_head", w_st3_true_head()); } catch (e) { console.log("w_st3_true_head", (e as Error).name); }
try { console.log("w_st3_true_tail", w_st3_true_tail()); } catch (e) { console.log("w_st3_true_tail", (e as Error).name); }
try { console.log("w_st3_null_all", w_st3_null_all()); } catch (e) { console.log("w_st3_null_all", (e as Error).name); }
try { console.log("w_st3_null_head", w_st3_null_head()); } catch (e) { console.log("w_st3_null_head", (e as Error).name); }
try { console.log("w_st3_null_tail", w_st3_null_tail()); } catch (e) { console.log("w_st3_null_tail", (e as Error).name); }
try { console.log("w_st3_undef_all", w_st3_undef_all()); } catch (e) { console.log("w_st3_undef_all", (e as Error).name); }
try { console.log("w_st3_undef_head", w_st3_undef_head()); } catch (e) { console.log("w_st3_undef_head", (e as Error).name); }
try { console.log("w_st3_undef_tail", w_st3_undef_tail()); } catch (e) { console.log("w_st3_undef_tail", (e as Error).name); }
try { console.log("w_st3_num_all", w_st3_num_all()); } catch (e) { console.log("w_st3_num_all", (e as Error).name); }
try { console.log("w_st3_num_head", w_st3_num_head()); } catch (e) { console.log("w_st3_num_head", (e as Error).name); }
try { console.log("w_st3_num_tail", w_st3_num_tail()); } catch (e) { console.log("w_st3_num_tail", (e as Error).name); }
try { console.log("w_st3_str_all", w_st3_str_all()); } catch (e) { console.log("w_st3_str_all", (e as Error).name); }
try { console.log("w_st3_str_head", w_st3_str_head()); } catch (e) { console.log("w_st3_str_head", (e as Error).name); }
try { console.log("w_st3_str_tail", w_st3_str_tail()); } catch (e) { console.log("w_st3_str_tail", (e as Error).name); }
try { console.log("w_window", w_window()); } catch (e) { console.log("w_window", (e as Error).name); }
