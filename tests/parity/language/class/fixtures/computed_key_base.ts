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
