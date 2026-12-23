import "./await_caller.ts";
export function make(n: number) { class T { n: number; constructor(n: number) { this.n = n; } up() { return this.n + 1; } get g() { return this.n; } } return new T(n); }
await 0;
console.log("a", JSON.stringify(make(1)));
