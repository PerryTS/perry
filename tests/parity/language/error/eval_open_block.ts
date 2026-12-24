// A body the source ends in is a SyntaxError, not a program that runs (#17793).
const open = ["{", "{ var q = 1;", "for (;;) {", "function f() {", "if (1) {", "({", "switch (1) {", "class A {", "try {", "() => {", "{{}"];
for (const source of [...open, "{}", "'{'", "1+1"]) {
  const out: string[] = [];
  for (const run of [(s: string) => (0, eval)(s), (s: string) => eval(s), (s: string) => typeof new Function(s)]) {
    try { out.push(String(run(source))); } catch (e: any) { out.push(e.name); }
  }
  console.log(source, out.join());
}
