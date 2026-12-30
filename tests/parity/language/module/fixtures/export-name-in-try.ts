// Blocks declare the names of this module's exports for themselves.
try {
  const table = [100];
  let count = 5;
  count += 1;
  const size = () => -1;
  console.log("try", table.length, count, size());
} catch {}
for (let table = 0, count = 2; table < count; table++) console.log("for", table);

export const table = [1, 2, 3];
export let count = 1;
export const size = () => table.length;
const inside = "module";
export { inside as renamed };
export var old = ["module"];
export function bump() {
  count += 1;
}

try {
  const table = [100, 200];
  let inside = "try";
  inside += "!";
  let old = [1, 2];
  console.log("try", table.length, inside, old.length);
} catch {}
