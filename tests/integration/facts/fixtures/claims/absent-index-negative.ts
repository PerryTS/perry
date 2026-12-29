// `findIndex` reads each index below its entry length with Get and no
// HasProperty test: the hole of `new Array(3)` reaches the predicate as
// `undefined`. Under PERRY_FACTS_SABOTAGE=noabsent the facts give the
// predicate the elements only: the witness of its Number parameter must
// report the `undefined`.
const a: number[] = new Array(3);
a[0] = 1;
a[2] = 3;
let sum = 0;
const at = a.findIndex((v) => {
  sum += v + 1;
  return v > 5;
});
console.log(at, sum);
