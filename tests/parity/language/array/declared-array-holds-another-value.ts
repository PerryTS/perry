// A binding declared as an array can hold any value at run time. A read with a
// key that is no element index is the ordinary property read of that value.
const parse = (text: string): any => JSON.parse('{"v":' + text + "}").v;
const texts = [
  '""', '"abcde"', '"abcdefgh"', "5", "5000000000", "1.1", "-1.1", "2.5e-310", "-2.5e-310",
  "true", "null", "{}", '{"a":1.1}', "[]", "[1,2]",
];
type Row = { x: number };
const reads: Record<string, (v: any) => any> = {
  last: (v) => { const d: number[] = v; return d[d.length - 1]; },
  parameter: (v) => { function f(d: number[]) { return d[d.length - 1]; } return f(v); },
  strings: (v) => { function f(d: string[]) { return d[d.length - 1]; } return f(v); },
  readonly: (v) => { function f(d: readonly number[]) { return d[d.length - 2]; } return f(v); },
  rows: (v) => { function f(d: Row[]) { return d[d.length - 1].x; } return f(v); },
  nested: (v) => { function f(d: number[][]) { return d[d.length - 1][0]; } return f(v); },
  middle: (v) => { function f(d: number[]) { return d[Math.floor(d.length / 2)]; } return f(v); },
  fraction: (v) => { function f(d: number[], i: number) { return d[i]; } return f(v, 0.5); },
  negative: (v) => { function f(d: number[], i: number) { return d[i]; } return f(v, -1); },
};
for (const name of Object.keys(reads)) {
  for (const text of texts) {
    try {
      console.log(name, text, reads[name](parse(text)));
    } catch (e: any) {
      console.log(name, text, e instanceof TypeError);
    }
  }
}
