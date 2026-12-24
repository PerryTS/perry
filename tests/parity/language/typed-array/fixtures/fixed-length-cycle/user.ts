import { log, run, tick } from "./log.ts";
import { pages, table } from "./owner.ts";
export function pages_read(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) s += pages[from + i]; return s; }
export function pages_store(from: number, n: number): any { for (let i = 0; i < n; i++) pages[from + i] = i + 7; return "stored"; }
export function pages_add(from: number, n: number): any { for (let i = 0; i < n; i++) pages[from + i]++; return "added"; }
export function pages_mixed(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += pages[i]; pages[from + i] = s; pages[i + 1] += 2; } return s; }
export function pages_heldRead(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += pages[from + i] + tick(i); s += pages[i]; } return s; }
export function pages_heldStore(from: number, n: number): any { for (let i = 0; i < n; i++) { pages[from + i] = i + tick(i); pages[i] = 3; } return "stored"; }
export function pages_heldAdd(from: number, n: number): any { for (let i = 0; i < n; i++) { pages[from + i]++; tick(i); pages[i] += 2; } return "added"; }
export function table_read(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) s += table[from + i]; return s; }
export function table_store(from: number, n: number): any { for (let i = 0; i < n; i++) table[from + i] = i + 7; return "stored"; }
export function table_add(from: number, n: number): any { for (let i = 0; i < n; i++) table[from + i]++; return "added"; }
export function table_mixed(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += table[i]; table[from + i] = s; table[i + 1] += 2; } return s; }
export function table_heldRead(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += table[from + i] + tick(i); s += table[i]; } return s; }
export function table_heldStore(from: number, n: number): any { for (let i = 0; i < n; i++) { table[from + i] = i + tick(i); table[i] = 3; } return "stored"; }
export function table_heldAdd(from: number, n: number): any { for (let i = 0; i < n; i++) { table[from + i]++; tick(i); table[i] += 2; } return "added"; }
run("pages read early", pages_read);
run("pages store early", pages_store);
run("pages add early", pages_add);
run("pages mixed early", pages_mixed);
run("pages heldRead early", pages_heldRead);
run("pages heldStore early", pages_heldStore);
run("pages heldAdd early", pages_heldAdd);
run("table read early", table_read);
run("table store early", table_store);
run("table add early", table_add);
run("table mixed early", table_mixed);
run("table heldRead early", table_heldRead);
run("table heldStore early", table_heldStore);
run("table heldAdd early", table_heldAdd);
