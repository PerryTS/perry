// A value that is not what its type says: each operation answers or throws as
// for any other value.
const values: any[] = [0.1, 5e-310, 1e-310, "abc", "a longer string", true, { length: 5 }];
const text = (value: any) => (typeof value === "function" ? "function" : String(value));
const run = (name: string, operation: () => any) => {
  try {
    console.log(name, text(operation()));
  } catch (error: any) {
    console.log(name, error.name);
  }
};

class Point {
  x = 1;
  sum() {
    return this.x;
  }
}

function read(list: number[], key: any) {
  return list[key];
}
function add(list: any[], key: any) {
  list[key] += 1;
  return list[key];
}
function fill(list: any[], key: any) {
  list[key] ??= 1;
  return list[key];
}
function call(operation: (n: number) => number) {
  return operation(1);
}
function method(point: Point) {
  return point.sum();
}

for (const value of values) {
  run("read", () => read(value, "length"));
  run("read name", () => read(value, "name"));
  run("read index", () => read(value, 0));
  if (typeof value === "object") {
    run("add", () => add(value, "length"));
    run("fill", () => fill(value, "other"));
  }
  run("call", () => call(value));
  run("method", () => method(value));
}
