import { later, js_natfix_num, js_natfix_firen } from "natfix";
{
  let n = 0;
  n = n + js_natfix_num();
  console.log("exact number", n === 0, n);
}
let late = 0;
later((x: number) => { late = x; return 7; });
{
  let r = 0;
  r = js_natfix_firen(9);
  console.log("primitive call runs kept callback", r === 0, r);
}
{
  let s = late;
  console.log("kept callback argument", s === 0, s);
}
