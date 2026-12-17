// A `var` read in a loop before its declarator sees what the declarator
// stored in the previous iteration (`undefined` only in the first): the
// declarator writes the one function-wide binding (ECMA-262 14.3.2.1).
// Whole-program facts once proved such a read `undefined` in every
// iteration, so `s` below was an int32 0 plus truncated sums.

function nums(n: number): number[] {
  const a: number[] = [];
  for (let i = 0; i < n; i++) a.push(i + 0.5);
  return a;
}

function forNullish(a: number[]): any {
  let s = 0;
  for (let k = 0; k < a.length; k++) { s = s + ((x as any) ?? 0); var x = a[k]; }
  return s + " " + x!;
}

function forTernary(a: number[]): any {
  let s = 0;
  for (let k = 0; k < a.length; k++) { s = s + (x === undefined ? 0 : x); var x: any = a[k]; }
  return s;
}

function forOr(a: number[]): any {
  let s = 0;
  for (let k = 0; k < a.length; k++) { s = s + ((x as any) || 0); var x = a[k]; }
  return s;
}

function whileLoop(a: number[]): any {
  let s = 0;
  let k = 0;
  while (k < a.length) { s = s + ((x as any) ?? 0); var x = a[k]; k++; }
  return s;
}

function doWhileLoop(a: number[]): any {
  let s = 0;
  let k = 0;
  do { s = s + ((x as any) ?? 0); var x = a[k]; k++; } while (k < a.length);
  return s;
}

function continueBetween(a: number[]): any {
  let s = 0;
  for (let k = 0; k < a.length; k++) {
    s = s + ((x as any) ?? 0);
    if (k % 7 === 3) continue;
    var x = a[k];
  }
  return s;
}

function breakBetween(a: number[]): any {
  let s = 0;
  for (let k = 0; k < a.length; k++) {
    s = s + ((x as any) ?? 0);
    if (k > 90) break;
    var x = a[k];
  }
  return s;
}

function oneBranch(a: number[]): any {
  let s = 0;
  for (let k = 0; k < a.length; k++) {
    s = s + ((x as any) ?? 0);
    if (k % 2 === 0) { var x = a[k]; }
  }
  return s;
}

function tryFinally(a: number[]): any {
  let s = 0;
  for (let k = 0; k < a.length; k++) {
    s = s + ((x as any) ?? 0);
    try { var x = a[k]; } finally { s = s + 0; }
  }
  return s;
}

function switchArms(a: number[]): any {
  let s = 0;
  for (let k = 0; k < a.length; k++) {
    s = s + ((x as any) ?? 0);
    switch (k % 3) { case 0: var x = a[k]; break; default: x = a[k]; }
  }
  return s;
}

function labeledContinue(a: number[]): any {
  let s = 0;
  outer: for (let r = 0; r < 2; r++) {
    for (let k = 0; k < a.length; k++) {
      s = s + ((x as any) ?? 0);
      var x = a[k];
      if (k > 50) continue outer;
    }
  }
  return s;
}

function declaredTwice(a: number[]): any {
  let s = 0;
  var x = 0;
  for (let k = 0; k < a.length; k++) { s = s + x; var x = a[k]; }
  return s;
}

// Controls: assignment writes, a read after the declarator, a closure read.
function assignedOutside(a: number[]): any {
  let s = 0;
  let x: any;
  for (let k = 0; k < a.length; k++) { s = s + (x ?? 0); x = a[k]; }
  return s;
}

function readAfter(a: number[]): any {
  let s = 0;
  for (let k = 0; k < a.length; k++) { var x = a[k]; s = s + x; }
  return s;
}

function closureRead(a: number[]): any {
  let s = 0;
  for (let k = 0; k < a.length; k++) { s = s + (() => (x as any) ?? 0)(); var x = a[k]; }
  return s;
}

function unwrittenInLoop(n: number): any {
  var x = 5;
  let t = 0;
  for (let k = 0; k < n; k++) { t = t + x; }
  return t;
}

const a = nums(100);
console.log("for ??", forNullish(a));
console.log("for ternary", forTernary(a));
console.log("for ||", forOr(a));
console.log("while", whileLoop(a));
console.log("do-while", doWhileLoop(a));
console.log("continue", continueBetween(a));
console.log("break", breakBetween(a));
console.log("one branch", oneBranch(a));
console.log("try/finally", tryFinally(a));
console.log("switch", switchArms(a));
console.log("labeled continue", labeledContinue(a));
console.log("declared twice", declaredTwice(a));
console.log("assigned outside", assignedOutside(a));
console.log("read after", readAfter(a));
console.log("closure read", closureRead(a));
console.log("unwritten in loop", unwrittenInLoop(4));
