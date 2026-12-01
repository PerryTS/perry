// `join()` without an argument separates with a comma in a program that spells no comma
// string. Every receiver is an `any`: a `join` on a known array would bring its own.
function joined(values: any): string {
  return values.join();
}
console.log(joined([1, [2, 3], null, undefined, 4]));
console.log(joined(Object.keys({ x: 1, y: 2 })));
console.log(joined([]).length, joined(["only"]));

class Row {
  cells: any;
  constructor(cells: any) {
    this.cells = cells;
  }
  text(): string {
    return this.cells.join();
  }
}
console.log(new Row(["p", "q"]).text());

async function inAsync(values: any): Promise<string> {
  return values.join();
}
inAsync([7, 8]).then((text) => console.log(text));
