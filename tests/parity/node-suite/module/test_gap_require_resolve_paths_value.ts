// `require.resolve.paths` returns an Array for a package name and `null` for
// a builtin module. Its own `valueOf` shortens the array of the loop.
import { createRequire } from "node:module";

const live: number[][] = [[]];
function sum(v: any): string {
  v.valueOf = () => {
    live[0].length = 1;
    return 1;
  };
  const h: any = { v };
  const a = [1, 2, 3, 4];
  live[0] = a;
  let s = 0;
  let n = 0;
  for (let i = 0; i < a.length; i++) {
    s += h.v * 1;
    n++;
  }
  return typeof v + " " + (v ? "truthy" : "falsy") + " " + s + " " + n;
}
const r: any = createRequire(import.meta.url);
console.log(sum(r.resolve.paths("x")));
console.log(r.resolve.paths("fs"));
