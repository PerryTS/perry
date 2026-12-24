// Regression test: object REST in a destructuring *assignment* (`({ a, ...rest } = obj)` —
// parenthesized assignment, not a `let`/`const` declaration) must bind `rest` to a fresh object of
// the remaining own properties. Perry previously *skipped* the rest element in the ...
// (1) statement form: `({ a, ...rest } = obj);`
let m: any, x: any, rest: any;
const props: any = { flexDirection: "column", children: 1, gap: 2, marginTop: 3 };
({ flexDirection: m, children: x, ...rest } = props);
console.log("stmt m:", m);
console.log("stmt rest:", JSON.stringify(rest));

// (2) expression form inside a comma-sequence (the React-Compiler shape:
//     `if (a = x, ({...} = q), cond) { ... }`).
let m2: any, rest2: any, sentinel = 0;
const props2: any = { flexDirection: "column", onClick: 0, gap: 9 };
if ((sentinel = 1, ({ flexDirection: m2, onClick: x, ...rest2 } = props2), rest2.gap === 9)) {
  console.log("expr m2:", m2, "sentinel:", sentinel);
}

// (3) the actual failure mode: flexDirection carried IN the rest, then defaulted.
let rest3: any;
const props3: any = { children: 7, flexDirection: "column" };
({ children: x, ...rest3 } = props3);
const resolved = rest3.flexDirection === void 0 ? "row" : rest3.flexDirection;
console.log("resolved flexDirection:", resolved);
