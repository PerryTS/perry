// Array literals of more than 16 elements whose elements are numbers: proven
// by the expression, only declared, and declared but not true, observed
// through reads, writes, growth, iteration and the usual methods.

function show(label: string, a: any[]): void {
  const parts: string[] = [];
  for (let i = 0; i < a.length; i++) {
    const v = a[i];
    parts.push((i in a ? typeof v : "hole") + ":" + (Object.is(v, -0) ? "-0" : typeof v === "object" ? JSON.stringify(v) : String(v)));
  }
  console.log(label, a.length, parts.join(" "));
}

function sum(a: number[]): number {
  let s = 0;
  for (let i = 0; i < a.length; i++) s += a[i];
  return s;
}

// Every element is a number by its expression.
function proven(x: number): number[] {
  return [
    x - 1, x * 2, x / 4, -x, x - 0.5, x * x, 1, -0, NaN,
    Infinity, 0.1, 1e300, x | 0, x >>> 1, Math.sqrt(x * 1), +x, x % 3, ~x, 7,
  ];
}

function constants(): number[] {
  return [0, -0, 1, -1, 1.5, NaN, Infinity, -Infinity, 2147483647, -2147483648,
    4294967295, 9007199254740991, 1e300, -1e300, 0.1, 16, 17, 18, 19, 20];
}

function counted(n: number): number[][] {
  const out: number[][] = [];
  for (let i = 0; i < n; i++) {
    out.push([i, i + 1, i + 2, i + 3, i + 4, i + 5, i + 6, i + 7, i + 8,
      i + 9, i + 10, i + 11, i + 12, i + 13, i + 14, i + 15, i + 16, i * 0.5]);
  }
  return out;
}

// Every element is a number only by its declaration.
function declared(a: number, b: number, c: number): number[] {
  return [a, 1, 2, 3, 4, 5, 6, 7, 8, b, 10, 11, 12, 13, 14, 15, 16, 17, c];
}

// The compiler knows nothing about three of the elements.
function open(a: any, b: any, c: any): any[] {
  return [a, 1, 2, 3, 4, 5, 6, 7, 8, b, 10, 11, 12, 13, 14, 15, 16, 17, c];
}

function edit(label: string, make: () => any[]): void {
  const stored = make();
  stored[3] = "text";
  show(label + " store text", stored);
  const objects = make();
  objects[0] = { k: 1 };
  objects[objects.length - 1] = [2];
  show(label + " store objects", objects);
  const removed = make();
  delete removed[5];
  show(label + " delete", removed);
  const longer = make();
  longer.push(1.25, "end");
  show(label + " push", longer);
  const far = make();
  far[far.length + 3] = -0;
  show(label + " far", far);
  const shorter = make();
  shorter.length = 4;
  shorter.unshift("first");
  show(label + " length", shorter);
  show(label + " slice", make().slice(2, 6).concat(["x"]));
  show(label + " fill", make().fill(undefined, 1, 3));
  console.log(label, make().indexOf(1), make().includes(NaN), make().lastIndexOf(7), JSON.stringify(make()));
}

show("proven", proven(9));
show("proven NaN", proven(NaN));
show("proven text", proven("5" as any));
show("proven object", proven({ valueOf() { return 6; } } as any));
show("constants", constants());
console.log("sums", sum(proven(9)), sum(constants()), sum(declared(1, 2, 3)));

let total = 0;
const rows = counted(3000);
for (const row of rows) total += sum(row);
console.log("counted", rows.length, total, JSON.stringify(rows[2999]));

const specials: any[] = [NaN, -0, 0, Infinity, 1.5, -7];
const others: any[] = ["text", "a longer text than the short form", { k: 1 }, [1, 2], null, undefined, true, 12n < 13n, () => 1];
for (const v of specials) {
  show("declared", declared(v, v, v));
  show("open", open(v, v, v));
}
for (const v of others) {
  const text = typeof v === "function" ? "function" : v;
  for (const make of [declared, open] as ((a: any, b: any, c: any) => any[])[]) {
    show(make.name + " first", make(text, 9, 18));
    show(make.name + " middle", make(0, text, 18));
    show(make.name + " last", make(0, 9, text));
  }
}

// The objects themselves are kept, not copies of them.
const item = { n: 1 };
const kept = [declared(item as any, 9, 18), declared(0, item as any, 18), declared(0, 9, item as any)];
item.n = 2;
for (let i = 0; i < 20000; i++) counted(1);
console.log("kept", (kept[0][0] as any).n, (kept[1][9] as any).n, (kept[2][18] as any).n);

// Holes.
const x = 4;
const holes = [x * 1, , x * 2, 3, 4, 5, 6, 7, 8, , 10, 11, 12, 13, 14, 15, 16, 17, ,];
show("holes", holes);
console.log("holes", Object.keys(holes).join(), JSON.stringify(holes), 1 in holes, 9 in holes, 18 in holes);

// Array.of.
show("of", Array.of(x - 1, x * 2, 2, 3, 4, 5, 6, 7, -0, NaN, 10, 11, 12, 13, 14, 15, 16, 17));
for (const v of ["text", { k: 1 }, undefined] as any[]) {
  show("of first", Array.of(v, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17));
  show("of middle", Array.of(0, 1, 2, 3, 4, 5, 6, 7, 8, v, 10, 11, 12, 13, 14, 15, 16, 17));
  show("of last", Array.of(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, v));
}

edit("edit proven", () => proven(9));
edit("edit constants", () => constants());
edit("edit declared", () => declared(1.5, 2, 3));

// Elements read from a number array: past its end and at a hole they are `undefined`.
const uses = (r: number[]): string => [r.length, r.includes(undefined as any), r.indexOf(2.5), r.lastIndexOf(8), typeof r[0], typeof r[9], typeof r[18], JSON.stringify(r), r.join(), JSON.stringify(r.slice(8, 11)), r.filter((v) => v === undefined).length, r.findIndex((v) => v === undefined), JSON.stringify([...r, 1].reverse()), JSON.stringify(r.sort((p, q) => q - p))].join(" ");
function readsOfParameter(s: number[], i: number): number[] {
  return [s[i], 1, 2, 3, 4, 5, 6, 7, 8, s[i + 1], 10, 11, 12, 13, 14, 15, 16, 17, s[i + 2]];
}
function readsOfLocal(i: number): number[] {
  const s = [1.5, 2.5, 3.5];
  return [s[i], 1, 2, 3, 4, 5, 6, 7, 8, s[i + 1], 10, 11, 12, 13, 14, 15, 16, 17, s[i + 2]];
}
function readsOfHoles(i: number): number[] {
  const s: number[] = [1.5, , 3.5, 2.5] as any;
  return [s[i], 1, 2, 3, 4, 5, 6, 7, 8, s[i + 1], 10, 11, 12, 13, 14, 15, 16, 17, s[i + 2]];
}
function readsOfFilled(i: number): number[] {
  const s: number[] = [];
  for (let k = 0; k < 4; k++) s.push(k + 0.5);
  return [s[i], 1, 2, 3, 4, 5, 6, 7, 8, s[i + 1], 10, 11, 12, 13, 14, 15, 16, 17, s[i + 2]];
}
const three = [1.5, 2.5, 3.5];
for (let i = 0; i < 6; i++) {
  console.log("reads", i, uses(readsOfParameter(three, i)));
  console.log("reads local", i, uses(readsOfLocal(i)));
  console.log("reads holes", i, uses(readsOfHoles(i)));
  console.log("reads filled", i, uses(readsOfFilled(i)));
}
