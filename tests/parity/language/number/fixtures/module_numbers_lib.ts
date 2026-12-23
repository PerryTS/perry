export let counter = 0;
export var total = 10;
export function bump() { counter++; total += counter; }
export function read() { return counter + total; }
