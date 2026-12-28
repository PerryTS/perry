export class List extends Array<number> {
  sum() { let s = 0; for (const v of this) s += v; return s; }
}
export class Own extends Array<number> {
  tag = "own";
  constructor(first: number) { super(); this.push(first); }
}
export class Bag extends Set<number> { n = 1; }
export class Dict extends Map<string, number> {}
export class Err extends Error { code = 7; }
export class Buf extends Uint8Array {}
export class Pattern extends RegExp {}
export class Later extends Promise<number> {}
