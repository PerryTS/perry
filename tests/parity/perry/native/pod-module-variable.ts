// A record in a module variable that functions assign and change.
import { u32, f64, type pod } from "perry/native";
type Point = pod<{ x: u32; y: f64 }>;
let top: Point = { x: u32(1), y: f64(0.5) };
const fixed: Point = { x: u32(2), y: f64(0.25) };
function assign(n: number): void {
  const q: any = { x: n, y: n / 2 };
  top = q;
}
function change(n: number): void {
  top.x = u32(n);
  fixed.x = u32(n);
}
console.log(top.x, top.y, fixed.x, fixed.y);
assign(7);
console.log(top.x, top.y, JSON.stringify(top));
change(9);
console.log(top.x, top.y, fixed.x, fixed.y);
top = { x: u32(3), y: f64(1.5) };
console.log(top.x, top.y);
assign(8);
console.log(top.x + 1, top.y);
// A copy and an argument are values of their own.
function grow(p: any): void {
  p.x = 99;
}
const copy: Point = top;
copy.x = u32(5);
grow(top);
grow(fixed);
console.log(top.x, copy.x, fixed.x);
function assignText(): void {
  top = "text" as any;
}
assignText();
try {
  console.log(top.x);
} catch (error) {
  console.log((error as Error).name);
}
let last: Point = { x: u32(1), y: f64(0.5) };
const assignLast = (n: number): void => {
  const q: any = { x: n, y: n * 2 };
  last = q;
};
assignLast(6);
console.log(last.x, last.y);
