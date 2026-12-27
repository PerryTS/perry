import "./reader.ts";
export class Base { x = 5; }
export function derive() { class D extends Base { y = 1; } const d = new D(); return d.x + d.y; }
