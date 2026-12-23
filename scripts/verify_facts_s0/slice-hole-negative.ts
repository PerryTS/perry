// `slice` skips an absent index, so its result has the receiver's hole. Under
// PERRY_FACTS_SABOTAGE=slicehole the facts call it dense: the array witness of
// the for-of must report the hole.
const a: number[] = new Array(3);
a[0] = 1;
a[2] = 3;
const r = a.slice();
let holes = 0;
for (const v of r) if (v === undefined) holes++;
console.log(holes);
