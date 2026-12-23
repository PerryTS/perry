// The Buffer `transcode` of the node:buffer namespace returns is an object a
// program can give its own `valueOf`, which shortens the array of the loop.
import * as buffer from "node:buffer";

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
console.log(sum((buffer as any).transcode(Buffer.from("ab"), "utf8", "latin1")));
