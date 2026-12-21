const root: any = {};
Object.defineProperty(root, "x", {
  configurable: true,
  get() { return this.value; },
  set(n) { this.value = n + 1; }
});
const middle = Object.create(root);
const leaf = Object.create(middle);
leaf.value = 2;
function exercise(o: any, n: number) {
  console.log(o.x, o.x = n, o.x, Object.hasOwn(o, "x"));
}
exercise(leaf, 5);
// Cross the 1024 unique additions that move property order into overflow.
for (let i = 0; i < 1100; i++) middle["padding_" + i] = i;
exercise(leaf, 7);
Object.defineProperty(middle, "x", {
  configurable: true,
  get() { return this.value * 2; },
  set(n) { this.value = n + 10; }
});
exercise(leaf, 9);
delete middle.x;
exercise(leaf, 11);
console.log(middle.padding_1099);
