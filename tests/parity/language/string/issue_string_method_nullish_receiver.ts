// Inline-lowered `String.prototype` methods on a nullish receiver coerced the receiver to
// `"undefined"` / `"null"` instead of throwing the member-access `TypeError`.
// `any`-typed receivers read out of a data structure, mirroring the real
// failure shape (`cell.value.codePointAt(0)` where `cell.value` is undefined).
const cells: { value: any }[] = [{ value: undefined }, { value: null }, { value: "abc" }];

function attempt(label: string, fn: () => any): string {
  try {
    const r = fn();
    return label + "=NOTHROW:" + String(r);
  } catch (e: any) {
    return label + "=" + e.message;
  }
}

const lines = [
  attempt("u.codePointAt", () => cells[0].value.codePointAt(0)),
  attempt("u.charCodeAt", () => cells[0].value.charCodeAt(0)),
  attempt("u.charAt", () => cells[0].value.charAt(0)),
  attempt("u.toUpperCase", () => cells[0].value.toUpperCase()),
  attempt("u.split", () => cells[0].value.split("")),
  attempt("n.codePointAt", () => cells[1].value.codePointAt(0)),
  attempt("n.charAt", () => cells[1].value.charAt(0)),
  // A real string receiver still works (no over-eager guard).
  attempt("ok.charAt", () => cells[2].value.charAt(1)),
  attempt("ok.codePointAt", () => cells[2].value.codePointAt(0)),
];

process.stdout.write(lines.join("\n") + "\n");
