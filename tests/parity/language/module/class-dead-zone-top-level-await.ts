// In a module with a top-level `await`, a function that runs before a class is
// declared throws, also after the first suspension.
const attempt = (f: () => unknown): string => { try { return "value " + String(f()); } catch (e) { return String(e); } };
const make = () => new Box(1).x;
function read() { return Box.n; }
const first = [attempt(make), attempt(read)];
await 0;
const second = [attempt(make), attempt(read)];
class Box {
  static n = 5;
  static own = attempt(() => new Box(3).x);
  x: number;
  constructor(x: number) { this.x = x; }
}
await 0;
console.log(first.join(" | "));
console.log(second.join(" | "));
console.log(Box.own, "|", attempt(make), "|", attempt(read));
export {};
