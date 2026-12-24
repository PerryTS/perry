// A loop that nothing reaches, inside a loop that runs: the program compiles,
// and the values of the outer loop are its own.
function afterReturn(n: number): number {
  while (n < 9) {
    n = n + 1;
    return n;
    for (let j = 3; j > 0; j--) {}
  }
  return 0;
}
function afterBreak(n: number): number {
  let sum = 0;
  for (let i = 0; i < n; i++) {
    sum += i + 1;
    break;
    for (let j = 0; j < n; j++) sum += j;
  }
  return sum;
}
function afterThrow(n: number): number {
  while (n < 9) {
    n = n + 1;
    throw n;
    for (let j = 0; j < 3; j++) {}
  }
  return 0;
}
function afterContinue(n: number): number {
  let sum = 0;
  outer: for (let i = 0; i < n; i++) {
    sum += i;
    continue outer;
    do {
      for (let j = 0; j < 3; j++) {}
    } while (sum < 0);
  }
  return sum;
}
console.log(afterReturn(1), afterReturn(9), afterBreak(3), afterContinue(4));
try {
  afterThrow(1);
} catch (e) {
  console.log("thrown", e);
}
