// #15504: a spread argument to splice() on a class field (`this.items`) is
// expanded, as it is on a local array, instead of being inserted as one
// nested array.
class Example {
  items = [0];
  tail: number[] = [1, 2, 3];
  run() {
    this.items.splice(0, 1, ...[1, 2]);
    console.log(JSON.stringify(this.items));
    const local = [0];
    local.splice(0, 1, ...[1, 2]);
    console.log(JSON.stringify(local));
    const extra = [7, 8];
    const removed = this.tail.splice(1, 1, "x" as any, ...extra);
    console.log(JSON.stringify(this.tail), JSON.stringify(removed));
  }
}
new Example().run();
