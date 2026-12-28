// `A` is an Array of Numbers of the fixed length 6 whose element 3 is never
// written: it is not dense, so the for-of tests each slot for a hole and
// reads `undefined` there. The fixed length bounds the loop's counter inside
// int32, which the indexed walk needs (an Array whose length changes gives
// the counter an i64 slot, and the walk is refused).
// Under PERRY_FACTS_SABOTAGE=walkfixed any Array of Numbers counts as an
// indexed receiver (immutable, dense, of fixed length), so the walk takes
// every index below the length as a present element with no hole test, and a
// normal build prints `undefined 6`. The read's witness must report the hole.
const A: number[] = new Array(6);
for (let i = 0; i < 6; i++) if (i !== 3) A[i] = i + 1;
function walk(): number {
  let s = 0;
  for (const v of A) s += v === undefined ? 100 : v;
  return s;
}
console.log(walk(), A.length);
