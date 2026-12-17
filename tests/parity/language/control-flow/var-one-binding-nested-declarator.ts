// A `var` is one binding of its function (or script/module), whatever block,
// loop head or pattern its declarator stands in (ECMA-262 VarDeclaredNames,
// 10.2.11 FunctionDeclarationInstantiation). A read before the declarator,
// outside its block, in an earlier iteration or in a closure sees what the
// declarator stored. Loop-head declarators once made a second binding the
// earlier reads never saw.

function forHead(n: number): any {
  let s = 0;
  const g = () => (j as any);
  for (let r = 0; r < n; r++) { s = s + ((j as any) ?? 0); for (var j = 0.5; j < 2; j++) {} }
  return [s, j, g()].join(",");
}

function forOf(a: number[]): any {
  let s = 0;
  const g = () => (v as any);
  for (let r = 0; r < 3; r++) { s = s + ((v as any) ?? 0); for (var v of a) {} }
  return [s, v, g()].join(",");
}

function forIn(a: number[]): any {
  let s = "";
  for (let r = 0; r < 3; r++) { s = s + ((p as any) ?? "-"); for (var p in a) {} }
  return s + "," + p;
}

function forHeadFromArray(a: number[]): any {
  let s = 0;
  for (let r = 0; r < a.length; r++) { s = s + ((x as any) ?? 0); for (var x = a[r]; x < 0; x++) {} }
  return s + "," + x;
}

function bodyBeforeAfter(a: number[]): any {
  let s = 0;
  s = s + ((x as any) ?? 0);
  for (let k = 0; k < a.length; k++) { var x = a[k]; }
  return s + ((x as any) ?? 0);
}

function forOfThenRead(a: number[]): any {
  let s = 0;
  for (let r = 0; r < 2; r++) { for (var v of a) { s += v; } s += (v as any) ?? 0; }
  return s;
}

function destructuringHead(xs: any[]): any {
  let s = 0;
  for (let r = 0; r < 2; r++) { s = s + ((a as any) ?? 0) + ((c as any) ?? 0); for (var { a, b: [c] } of xs) {} }
  return s + "," + a + "," + c;
}

function labeledAndLoops(n: number): any {
  let s = 0;
  for (let r = 0; r < n; r++) {
    s = s + ((q as any) ?? 0) + ((m as any) ?? 0);
    lab: { var q = r + 0.25; break lab; }
    let i = 0;
    while (i < 2) { var m = i + 1; i++; }
  }
  return s + "," + q + "," + m;
}

function parameterName(p: any): any {
  const before = p;
  for (var p of [4, 5]) {}
  return before + "," + p;
}

function catchParameter(): any {
  const out: any[] = [];
  try { throw "boom"; } catch (e) { var e: any = "inner"; out.push(e); }
  out.push(String(e));
  return out.join(",");
}

function closuresShareOne(): any {
  const fs: any[] = [];
  for (let r = 0; r < 3; r++) { fs.push(() => k); for (var k = r * 10; k < r * 10 + 1; k++) {} }
  return fs.map((h) => h()).join(",");
}

const arrow = (n: number): any => {
  let s = 0;
  for (let r = 0; r < n; r++) { s = s + ((j as any) ?? 0); for (var j = 2; j < 3; j++) {} }
  return s + "," + j;
};

class StaticBlock {
  static out: any;
  static {
    const o: any[] = [];
    for (let r = 0; r < 2; r++) { o.push((x as any) ?? "u"); for (var x of [1, 2]) {} }
    StaticBlock.out = o.join(",") + "|" + x;
  }
}

function* generator(n: number): any {
  for (let r = 0; r < n; r++) { yield (j as any) ?? "u"; for (var j = 5; j < 6; j++) {} }
  return j;
}

async function asyncFn(n: number): Promise<any> {
  let s = 0;
  for (let r = 0; r < n; r++) { await null; s = s + ((j as any) ?? 0); for (var j = 2; j < 3; j++) {} }
  return s + "," + j;
}

console.log(forHead(3));
console.log(forOf([1.5, 2, 7]));
console.log(forIn([1, 2, 3]));
console.log(forHeadFromArray([1.5, 2.5, 4]));
console.log(bodyBeforeAfter([1, 2, 99.5]));
console.log(forOfThenRead([1, 2, 3]));
console.log(destructuringHead([{ a: 1, b: [2] }, { a: 3, b: [4] }]));
console.log(labeledAndLoops(3));
console.log(parameterName(1));
console.log(catchParameter());
console.log(closuresShareOne());
console.log(arrow(3));
console.log(StaticBlock.out);
console.log([...generator(3)].join(","));

const top: any[] = [];
for (let r = 0; r < 3; r++) { top.push((tj as any) ?? "u"); for (var tj = 1; tj < 2; tj++) {} }
for (var tv of [7, 8]) {}
console.log(top.join(",") + "|" + tj + "|" + tv);

asyncFn(3).then((v) => console.log(v));
