// A name that `const` declares in the head of a classic `for` cannot be assigned.
const show = (name: string, run: () => any) => {
  try {
    console.log(name, run());
  } catch (e: any) {
    console.log(name, e.name, e.message.startsWith("Assignment to constant variable"));
  }
};

show("array", () => { for (const [a] = [1]; ; ) { (a as any) = 6; return "no error"; } });
show("object", () => { for (const { a } = { a: 1 }, b = 2; ; ) { (a as any) += b; return "no error"; } });
show("name", () => { for (const a = 1; ; ) { (a as any) = 6; return "no error"; } });
show("second name", () => { for (const a = 1, b = a; ; ) { (b as any) = 6; return "no error"; } });
show("closure", () => { for (const a = 1; ; ) { (() => { (a as any) = 6; })(); return "no error"; } });
show("update", () => {
  let runs = 0;
  try { for (const i = 0; i < 3; (i as any)++) runs++; } catch (e: any) { return [runs, e.name].join(); }
  return "no error";
});
show("read", () => { let r = 0; for (const n = 3, [step] = [1]; r < n; r += step); return r; });
show("let", () => { let r = 0; for (let { a } = { a: 1 }; a < 3; a++) r += a; return r; });
show("var", () => { for (var [a] = [1]; a < 3; a++); return a; });
show("shadowed", () => { let a = 1; for (const a = 2; ; ) { let b = a; b = 3; { let a = b; a = 4; } break; } a = 5; return a; });

for (const { a } = { a: 1 }; ; ) { try { (a as any) = 6; console.log("no error"); } catch (e: any) { console.log(e.name); } break; }
for (const a = 1; ; ) { try { (a as any) = 6; console.log("no error"); } catch (e: any) { console.log(e.name); } break; }
