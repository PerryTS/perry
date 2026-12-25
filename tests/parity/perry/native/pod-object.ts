// A record that becomes an object: each round of a loop has its own, and it
// stays the same object for as long as the record is in use.
import { u32, f64, type pod } from "perry/native";
type Point = pod<{ x: u32; y: f64 }>;
const top: string[] = [];
for (let i = 0; i < 3; i++) {
  const p: Point = { x: u32(i), y: f64(i / 2) };
  top.push(Object.values(p).join());
  top.push(String(p.x));
}
console.log(top.join(" "));
function inside(n: number): string {
  const out: string[] = [];
  for (let i = 0; i < n; i++) {
    const p: Point = { x: u32(i), y: f64(i / 2) };
    out.push(Object.values(p).join());
    out.push(String(p.x));
  }
  return out.join(" ");
}
console.log(inside(3));
function copies(n: number): string {
  const out: string[] = [];
  const from: Point = { x: u32(0), y: f64(0) };
  for (let i = 0; i < n; i++) {
    from.x = u32(i);
    const p: Point = from;
    out.push(Object.values(p).join());
  }
  return out.join(" ");
}
console.log(copies(3));

function busy(): number {
  const event: Point = { x: u32(7), y: f64(1.5) };
  console.log(Object.values(event).join());
  let kept: unknown[] = [];
  let wrong = 0;
  for (let i = 0; i < 300_000; i++) {
    event.x = u32(i);
    kept.push({ i, text: "x" + i });
    if (kept.length > 1000) kept = [];
    if (event.x !== i) wrong++;
  }
  return wrong;
}
console.log(busy());

// Another record assigned to the variable, on every path or only on one.
function show(p: any): string {
  return p.x + "," + p.y;
}
function other(n: number): Point {
  const q: any = { x: n, y: n / 2 };
  return q;
}
function churn(): void {
  let kept: unknown[] = [];
  for (let i = 0; i < 300_000; i++) {
    kept.push({ i, text: "x" + i });
    if (kept.length > 1000) kept = [];
  }
}
function assigned(objectFirst: boolean): string {
  let p: Point = { x: u32(1), y: f64(0.5) };
  if (objectFirst) Object.values(p);
  p = other(7);
  churn();
  return p.x + "," + p.y;
}
console.log(assigned(false), assigned(true));
function maybe(assign: boolean): string {
  let p: Point = { x: u32(1), y: f64(0.5) };
  if (assign) p = other(7);
  return p.x + "," + p.y + " " + JSON.stringify(p);
}
console.log(maybe(false), maybe(true));
function copied(): string {
  const a: Point = { x: u32(1), y: f64(0.5) };
  let b: Point = a;
  b.x = u32(2);
  const first = show(a) + " " + show(b);
  b = a;
  b.x = u32(3);
  const c: Point = b;
  b.x = u32(4);
  return first + " " + show(a) + " " + show(b) + " " + show(c);
}
console.log(copied());
function independent(): string {
  const q: any = { x: 1, y: 2 };
  let p: Point = { x: u32(1), y: f64(0.5) };
  p = q;
  p.x = u32(9);
  return show(q) + " " + show(p);
}
console.log(independent());
// A value that is no such record throws, and the variable keeps its values.
for (const value of [5, 1.1, "text", { x: "text", y: 1 }, { x: 4, y: "text" }]) {
  let p: Point = { x: u32(1), y: f64(0.5) };
  try {
    p = value as any;
  } catch (error) {
    console.log((error as Error).name, show(p));
  }
}
function rounds(): string {
  let p: Point = { x: u32(1), y: f64(0.5) };
  let sum = 0;
  for (let i = 0; i < 3; i++) {
    sum += p.x + p.y;
    p = other(i * 2);
  }
  return sum + " " + show(p);
}
console.log(rounds());
