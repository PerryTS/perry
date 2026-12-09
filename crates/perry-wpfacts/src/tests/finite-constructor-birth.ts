class First { tag() { return 1; } }
class Second { tag() { return 2; } }
class Cell { constructor(public payload: any) {} }
const target = new Cell(new First());
const source = new Cell(new Second());
console.log(target.payload.tag(), source.payload.tag());
