// A `const` leaf in a destructuring assignment throws
// `TypeError: Assignment to constant variable.` at that element, after the
// earlier elements are assigned and before the later ones (#16804).

function report(label: string, run: () => void): void {
  try {
    run();
    console.log(label, "no throw");
  } catch (e: any) {
    console.log(label, "threw", e.name + ": " + e.message);
  }
}

const c = 0;
let a: any = "a0";
let b: any = "b0";

report("array:", () => {
  // @ts-ignore
  [a, c, b] = [1, 2, 3];
});
console.log("after array:", a, b, c);

report("object key:", () => {
  // @ts-ignore
  ({ p: a, q: c, r: b } = { p: 4, q: 5, r: 6 });
});
console.log("after object key:", a, b, c);

report("object shorthand:", () => {
  // @ts-ignore
  ({ a, c, b } = { a: 7, c: 8, b: 9 });
});
console.log("after shorthand:", a, b, c);

report("shorthand default:", () => {
  // @ts-ignore
  ({ a, c = 10 } = { a: 11 });
});
console.log("after shorthand default:", a, c);

report("element default:", () => {
  // @ts-ignore
  [a, c = 12] = [13];
});
console.log("after element default:", a, c);

report("nested:", () => {
  // @ts-ignore
  [a, [b, { x: c }]] = [14, [15, { x: 16 }]];
});
console.log("after nested:", a, b, c);

report("array rest:", () => {
  // @ts-ignore
  [a, ...c] = [17, 18];
});
console.log("after array rest:", a, c);

report("object rest:", () => {
  // @ts-ignore
  ({ a, ...c } = { a: 19, z: 20 });
});
console.log("after object rest:", a, c);

report("as value:", () => {
  // @ts-ignore
  const r = ([a, c] = [21, 22]);
  console.log("unreachable", r);
});
console.log("after as value:", a, c);

report("fn-local const:", () => {
  const k = "k";
  let m = "m";
  // @ts-ignore
  [m, k] = ["m1", "k1"];
  console.log("unreachable", m, k);
});

report("for-of array head:", () => {
  // @ts-ignore
  for ([a, c] of [[23, 24]]) { console.log("body ran"); }
});
console.log("after for-of array head:", a, c);

report("for-of object head:", () => {
  // @ts-ignore
  for ({ a, c } of [{ a: 25, c: 26 }]) { console.log("body ran"); }
});
console.log("after for-of object head:", a, c);

report("for-of empty:", () => {
  // @ts-ignore
  for ([c] of []) { console.log("body ran"); }
});

function* closing() {
  try {
    yield 27;
    yield 28;
    yield 29;
  } finally {
    console.log("iterator closed");
  }
}

report("iterator closed:", () => {
  // @ts-ignore
  [a, c, b] = closing();
});
console.log("after iterator closed:", a, b, c);

async function main(): Promise<void> {
  const o: any = {};
  try {
    // A key holding `await` keeps the pattern on the expression lowering.
    // @ts-ignore
    [a, c, o[await "p"]] = [30, 31, 32];
    console.log("await: no throw");
  } catch (e: any) {
    console.log("await: threw", e.name + ": " + e.message);
  }
  console.log("after await:", a, c, o.p);
}

main();
