// Both spellings choose the same property. The new value changes its type.
class Pair { xyz = 1; wyz = 2; }
function update(first: string) {
  const p: any = new Pair();
  const a = first === "x" ? "x" : "w";
  const b = "y", c = "z";
  p[a + b + c] = "sum";
  console.log(p.xyz, p.wyz, typeof p.xyz, typeof p.wyz);
  p[`${a}${b}${c}`] = "template";
  console.log(p.xyz, p.wyz, p[a + (b + c)]);
}
update("x");
update("w");
