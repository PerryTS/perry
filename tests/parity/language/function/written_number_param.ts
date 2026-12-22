// A parameter the body assigns or steps. Where every caller passes a Number
// and every write stores one, it is a plain double for the whole body; one
// non-Number argument, a short call or one non-Number write keeps it generic.

// Stepped and assigned in a loop, then returned.
function scan(data: number[], pos: number, stop: number): number {
  let sum = 0;
  while (pos < stop) {
    sum += data[pos];
    pos++;
    if (sum > 40) pos = stop;
  }
  return sum * 1000 + pos;
}
const data = [3, 5, 8, 13, 21, 34, 55, 89];
console.log(scan(data, 0, 8), scan(data, 2, 5), scan(data, 7, 8), scan(data, 8, 8));

// Assigned in both arms of an `if`.
function clampStep(v: number, lo: number, hi: number): number {
  if (v < lo) {
    v = lo + 0.5;
  } else {
    v = v > hi ? hi : v * 2;
  }
  v -= 0.25;
  return v;
}
console.log(clampStep(-3, 0, 10), clampStep(4, 0, 10), clampStep(40, 0, 10), clampStep(NaN, 0, 10));

// Compound writes, -0, NaN and Infinity stay exact.
function fold(x: number, k: number): string {
  x *= k;
  x %= 7;
  x = -x;
  --x;
  x /= 0;
  return String(x) + "/" + Object.is(k * 0, -0);
}
console.log(fold(3, 5), fold(0, -1), fold(NaN, 1), fold(7, 1));

// A String on one path only: the parameter is not a Number binding.
function label(v: any, flip: boolean): any {
  if (flip) v = "n" + v;
  else v++;
  v += 1;
  return v;
}
console.log(label(1, false), label(1, true), typeof label(2, false), typeof label(2, true));

// One caller passes a String; the body only steps it.
function bump(v: any, n: number): any {
  for (let i = 0; i < n; i++) v++;
  return v;
}
console.log(bump(1, 3), bump("41", 1), bump(1.5, 2), bump("x", 1));

// A short call leaves the parameter `undefined`.
function short(v?: any): any {
  v++;
  return v;
}
console.log(short(1), (short as any)(), short(null), short(true));

// Captured by a closure that writes it: the parameter stays a cell.
function counter(start: number): () => number {
  start++;
  return () => {
    start += 2;
    return start;
  };
}
const next = counter(10);
console.log(next(), next(), counter(0.5)());

// Captured by a closure that only reads it.
function reader(base: number, n: number): number {
  const get = () => base;
  for (let i = 0; i < n; i++) base += i;
  return get() + base;
}
console.log(reader(1, 4), reader(0.5, 0));

// A default initializer, a rest parameter and a destructuring parameter.
function withDefault(a: number, b: number = a * 2): number {
  b++;
  a += b;
  return a;
}
function withRest(a: number, ...rest: number[]): number {
  a += rest.length;
  a++;
  return a + (rest[0] ?? 0);
}
function withPattern({ a, b }: { a: number; b: number }, [c]: number[], k: number): number {
  a++;
  c += b;
  k += a + c;
  return k;
}
console.log(withDefault(1), withDefault(1, 5), withRest(1), withRest(1, 2, 3), withPattern({ a: 1, b: 2 }, [3], 4));

// A method, an arrow function and a function expression.
class Cursor {
  total = 0;
  advance(pos: number, by: number): number {
    while (by > 0) {
      pos += 1;
      by--;
      this.total++;
    }
    return pos;
  }
  static twice(v: number): number {
    v *= 2;
    return v;
  }
}
const cur = new Cursor();
const arrow = (v: number, n: number): number => {
  while (n-- > 0) v = v * 2 + 1;
  return v;
};
const fnExpr = function (v: number): number {
  v = v + 0.5;
  v++;
  return v;
};
console.log(cur.advance(5, 3), cur.advance(0.5, 2), cur.total, Cursor.twice(21), arrow(1, 3), fnExpr(1));

// `var` of the parameter's name declares it again.
function redeclared(v: number): number {
  var v = v + 1;
  v++;
  return v;
}
console.log(redeclared(1));

// Recursion: every frame's parameter is its own.
function depth(n: number, acc: number): number {
  if (n <= 0) return acc;
  acc += n;
  n--;
  return depth(n, acc) + n;
}
console.log(depth(10, 0));
