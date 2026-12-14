export class Shape { s = 1; area(): number { return 0; } }
export class Square extends Shape { side = 2; area(): number { return this.side * this.side; } }
