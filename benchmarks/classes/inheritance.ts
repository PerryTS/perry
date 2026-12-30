// sizes: 1000 8000
// operation: one object of a subclass made and called, 1000 per unit
const N = Number(process.argv[2] ?? 1);
class Shape { name: string; constructor(name: string) { this.name = name; } area(): number { return 0; } describe(): number { return this.area() + this.name.length; } }
class Rect extends Shape { w: number; h: number; constructor(w: number, h: number) { super("rect"); this.w = w; this.h = h; } area(): number { return this.w * this.h; } }
class Square extends Rect { constructor(s: number) { super(s, s); this.name = "square"; } }
class Circle extends Shape { r: number; constructor(r: number) { super("circle"); this.r = r; } area(): number { return 3 * this.r * this.r; } }
let sum = 0;
for (let r = 0; r < N; r++) {
  const shapes: Shape[] = [];
  for (let i = 0; i < 1000; i++) shapes.push(i % 3 === 0 ? new Rect(i, 2) : i % 3 === 1 ? new Square(i) : new Circle(i));
  for (const s of shapes) sum += s.describe();
}
console.log(sum);
