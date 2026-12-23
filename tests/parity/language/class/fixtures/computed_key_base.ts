export class ImportedBase {
  a = 1;
  [Symbol.toStringTag] = "Imported";
  b = 2;
  base() { return this.a + this.b; }
}
export class ImportedTotal {
  ["pre" + "fix"] = "text";
  total = 0;
  add(n: number) { this.total += n; return this.total; }
}
export class ImportedWrites {
  a = 1;
  ["c" + "k"] = "text";
  b: any = 2;
  list: number[] = [];
  push(n: number) { this.list.push(n); this.b = n; return this.list.length; }
}
export class ImportedPrivate { a = 1; #p = 5; b = 2; [Symbol.for("ck")] = "S"; c = 3; hidden() { return this.#p; } }
export class ImportedMembers { a = 1; [Symbol.iterator]() { return [1][Symbol.iterator](); } get [Symbol.toStringTag]() { return "M"; } b = 2; }
export class ImportedSame { a = 1; b = 2; ["a"] = 5; ["z"] = 6; z = 7; c = 3; }
