// parity-gc: stress
// The two lists are temporaries: once their elements are read, only the
// function that builds the result knows the strings.
import { diff } from "node:util";
const list = (c: string, from: number, to: number) => {
  const out: string[] = [];
  for (let i = from; i < to; i++) out.push(c.repeat(40) + i);
  return out;
};
const result = diff(list("a", 0, 12), list("a", 4, 16));
for (const [op, text] of result) console.log(op, text);
