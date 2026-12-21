// A destructuring-assignment target naming an undeclared identifier is a
// run-time reference, as in `name = v`: a sloppy script creates a global, and
// strict code throws ReferenceError when the store runs (#16805).

function report(label: string, run: () => void): void {
  try {
    run();
    console.log(label, "no throw");
  } catch (e: any) {
    console.log(label, "threw", e.name + ": " + e.message);
  }
}

const g: any = globalThis;

// @ts-ignore
for ([neverAssigned] of []) {}
console.log("empty for-of:", "neverAssigned" in g);

// @ts-ignore
for ([u1, { u2 }] of [[1, { u2: 2 }]]) {}
console.log("for-of:", g.u1, g.u2);

// @ts-ignore
[u3, ...u4] = [3, 4, 5];
console.log("array:", g.u3, g.u4);

// @ts-ignore
({ u5, k: u6 = 6, ...u7 } = { u5: 5, z: 7 });
console.log("object:", g.u5, g.u6, g.u7);

// @ts-ignore
console.log("read back:", u1, u3, u5);

report("strict fn:", () => {
  "use strict";
  let before = 0;
  // @ts-ignore
  [before, s1] = [1, 2];
});
console.log("strict fn global:", "s1" in g);

report("strict for-of:", () => {
  "use strict";
  // @ts-ignore
  for ({ s2 } of [{ s2: 1 }]) {}
});

report("strict for-of empty:", () => {
  "use strict";
  // @ts-ignore
  for ([s3] of []) {}
});

class K {
  static run(): void {
    // @ts-ignore
    [s4] = [1];
  }
}
report("class body:", () => K.run());
console.log("class global:", "s4" in g);
