// A const pattern in a loop head cannot be assigned in the body.
const attempt = (name: string, run: () => void) => {
  try {
    run();
    console.log(name, "no error");
  } catch (e: any) {
    console.log(name, e.name, e.message);
  }
};
function* pairs() {
  yield [1, { b: 2 }] as any;
}
attempt("array", () => {
  for (const [a] of [[1]]) (a as any) = 6;
});
attempt("object", () => {
  for (const { x, ...rest } of [{ x: 1, y: 2 }]) (rest as any) = x;
});
attempt("default", () => {
  for (const [a, b = a] of [[1]] as any) b++;
});
attempt("generator", () => {
  for (const [a, { b }] of pairs()) b += a;
});
attempt("generator name", () => {
  for (const p of pairs()) (p as any) = 1;
});
attempt("map", () => {
  for (const [k, v] of new Map([[1, 2]])) (v as any) = k;
});
attempt("in", () => {
  for (const [c] in { ab: 1 } as any) c = "z";
});
attempt("let", () => {
  for (let [a] of [[1]]) a = 6;
  for (let [a, { b }] of pairs()) b = a;
});
try {
  for (const [a] of [[1]]) (a as any) = 6;
  console.log("no error");
} catch (e: any) {
  console.log(e.name, e.message);
}
try {
  for (const [, { b }] of pairs()) (b as any) = 6;
  console.log("no error");
} catch (e: any) {
  console.log(e.name, e.message);
}
