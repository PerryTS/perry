console.log("counted runs");
export let count = 0;
export function next(): number {
  return ++count;
}
