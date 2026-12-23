import "./factory_caller.ts";
export function plain(n: number) { class Cell { a: number; constructor(a: number) { this.a = a; } } return new Cell(n); }
export function methods(n: number) { class M { a: number; constructor(a: number) { this.a = a; } next() { return ++this.a; } } return new M(n); }
