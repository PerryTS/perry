// A `var` declarator in a loop writes the function's one binding of the name
// (ECMA-262 14.3.2.1): the loop test that reads it, the next iteration and
// the code after the loop see the value it stored. Loop scans that counted
// only assignments once kept the first Array's length for `i < a.length`
// (the loop ran past the end of the new Array) and kept `var x = a[k]` in
// a per-iteration register, so a read after the loop saw the old value.

function arrayInBranch(): any {
  var a: any = [1, 2, 3, 4, 5, 6, 7, 8];
  let s = 0;
  for (let i = 0; i < a.length; i++) { s += a[i] ?? 100; if (i === 1) { var a: any = [1, 2]; } }
  return s;
}

function arrayDirect(): any {
  var a: any = [1, 2, 3, 4, 5, 6, 7, 8];
  let s = 0;
  let n = 0;
  for (let i = 0; i < a.length; i++) { s += a[i] ?? 100; n++; var a: any = [1, 2]; }
  return s + "," + n;
}

function stringLength(): any {
  var str: any = "abcdefgh";
  let s = "";
  for (let i = 0; i < str.length; i++) { s += str[i] ?? "?"; if (i === 1) { var str: any = "xy"; } }
  return s;
}

function nestedTry(): any {
  var a: any = [1, 2, 3, 4, 5, 6, 7, 8];
  let s = 0;
  for (let i = 0; i < a.length; i++) { s += a[i] ?? 100; { if (i === 2) { try { var a: any = [9]; } finally {} } } }
  return s;
}

function forOfHead(): any {
  var a: any = [1, 2, 3, 4, 5, 6, 7, 8];
  let s = 0;
  for (let i = 0; i < a.length; i++) { s += a[i] ?? 100; if (i === 1) { for (var a of [[5, 5]]) {} } }
  return s;
}

function whileLoop(): any {
  var a: any = [1, 2, 3, 4, 5, 6, 7, 8];
  let s = 0;
  let i = 0;
  while (i < a.length) { s += a[i] ?? 100; if (i === 1) { var a: any = [1, 2]; } i++; }
  return s;
}

function destructuring(): any {
  var a: any = [1, 2, 3, 4, 5, 6, 7, 8];
  let s = 0;
  for (let i = 0; i < a.length; i++) { s += a[i] ?? 100; if (i === 1) { var [a] = [[1, 2]] as any; } }
  return s;
}

function typedArray(): any {
  var t: any = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]);
  let s = 0;
  for (let i = 0; i < t.length; i++) { s += t[i] ?? 100; if (i === 1) { var t: any = new Float64Array(2); } }
  return s;
}

function elementThenRead(a: number[]): any {
  for (let k = 0; k < a.length; k++) { var x = a[k]; }
  return x!;
}

function elementWithWork(a: number[]): any {
  let s = 0;
  for (let k = 0; k < a.length; k++) { var x = a[k]; s += x; }
  return s + "," + x!;
}

function counterRedeclared(): any {
  let s = 0;
  for (var i = 0; i < 10; i++) { s += i; if (i === 3) { var i = 7; } }
  return s + "," + i;
}

console.log(arrayInBranch());
console.log(arrayDirect());
console.log(stringLength());
console.log(nestedTry());
console.log(forOfHead());
console.log(whileLoop());
console.log(destructuring());
console.log(typedArray());
console.log(elementThenRead([1, 2, 99.5]));
console.log(elementWithWork([1, 2, 99.5]));
console.log(counterRedeclared());
