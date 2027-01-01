// The source text of functions and classes has blanks where the types were.
class Point<T> extends (Object as any)<T> implements Iterable<T> {
  private readonly x: number = 1;
  declare y: string;
  static z?: number;
  move?(by: T, times?: number): void { const t = by as any; }
  public static async make<U>(this: unknown, a: U): Promise<U> { return a!; }
  private *[Symbol.iterator](): any {}
  protected get size(): number { return 1; }
}
function pick(a: number, b?: string): string { interface I { q: 1 } return b!; }
abstract class Shape { abstract area(): number; }
const arrows = [
  (a: number): number => a + 1,
  <T,>(a: T) => a as unknown as string,
  async <T,>(a: T, { b }: { b: T } = {} as any): Promise<T> => a satisfies T,
  (a: number): {
    b: number
  } => ({ b: a }),
];
const made = { m<T>(a: T): T { return a; }, n(a: "ñ漢😀") { return a; } };
for (const value of [Point, pick, Shape, ...arrows, made.m, made.n, Point.make, Point.prototype.move,
  (Point.prototype as any)[Symbol.iterator],
  Object.getOwnPropertyDescriptor(Point.prototype, "size")!.get]) {
  console.log(JSON.stringify(String(value)));
}
console.log(new Function("return " + pick)()(1, "b"), (0, eval)("(" + arrows[3] + ")")(2).b);
