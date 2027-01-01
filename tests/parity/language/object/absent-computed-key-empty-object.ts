// A computed read of an absent key on an object with no keys is `undefined`.
// Array-index strings are read through the runtime by-key operation.
const indexes: string[] = ["0", "7", "1000000000"];
const names: string[] = ["a", "missing", "a_name_longer_than_a_short_string"];
const made: any = new Object();
const literal: any = {};
for (const key of indexes) {
  console.log(key, made[key], made[key], literal[key]);
}
for (const key of names) {
  console.log(key, made[key], literal[key]);
}
made[indexes[1]] = 1;
console.log(made[indexes[1]], made[indexes[0]], Object.keys(made).join());
delete made[indexes[1]];
console.log(made[indexes[1]], Object.keys(made).length);
