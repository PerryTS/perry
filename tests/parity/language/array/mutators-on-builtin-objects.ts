// Array.prototype's mutators are generic: on a Map or a Date they write
// index properties and `length`, and leave the entries alone.
const make: Record<string, () => any> = {
  Map: () => new Map([[1, 2]]),
  Set: () => new Set([1]),
  WeakMap: () => new WeakMap(),
  Date: () => new Date(0),
  RegExp: () => /x/,
  Error: () => new Error("x"),
  Promise: () => Promise.resolve(1),
};
const proto: any = Array.prototype;
for (const [name, build] of Object.entries(make)) {
  const target = build();
  console.log(name, proto.push.call(target, "a", "b"), target.length, target[0], target[1], target.size);
  console.log(name, proto.pop.call(target), target.length, 1 in target);
  console.log(name, proto.unshift.call(target, "c", "d"), target[0], target[2], target.length);
  console.log(name, proto.shift.call(target), target[0], target.length);
  console.log(name, proto.splice.call(target, 0, 1, "e", "f").join(), target[0], target[1], target.length);
  console.log(name, proto.reverse.call(target) === target, target[0]);
  Object.freeze(target);
  try {
    console.log(proto.push.call(target, 1));
  } catch (error: any) {
    console.log(name, error.name);
  }
}
