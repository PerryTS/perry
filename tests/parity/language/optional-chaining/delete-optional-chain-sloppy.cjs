// Sloppy code: a member that stays is `false`, not an error.
const frozen = Object.freeze({ x: 1 });
console.log(delete frozen?.x, frozen.x);
const o = { x: 1, y: { z: 1 } };
console.log(delete o?.x, delete o?.y.z, JSON.stringify(o));
const list = [1, 2];
console.log(delete list?.length, delete list?.[0], 0 in list);
const scope = { y: { z: 1, w: 2 }, none: null };
with (scope) {
  console.log(delete y?.z, delete none?.z, JSON.stringify(y));
}
