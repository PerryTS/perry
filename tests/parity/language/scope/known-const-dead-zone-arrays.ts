// The compiler knows the numbers of a `const` array that nothing changes and uses
// them without the variable. The read still happens: it throws until the
// declaration has run.
const attempt = (name: string, run: () => unknown): void => {
  try {
    console.log(name, String(run()));
  } catch (error) {
    console.log(name, (error as Error).name, (error as Error).message);
  }
};
function readInSwitch(op: number): number {
  switch (op) {
    case 0:
      const SIZES = [10, 20, 30];
      return SIZES[0] + SIZES[2];
    default:
      return SIZES[1];
  }
}
function readFromClosure(): string {
  const early = () => SIZES[1];
  attempt("read from a closure", early);
  const SIZES = [10, 20, 30];
  return `${early()} ${SIZES[2]}`;
}
function readFromFunction(): string {
  attempt("read from a function", early);
  const SIZES = [10, 20, 30];
  function early(): number {
    return SIZES[0] * 2;
  }
  return `${early()} ${SIZES[0]}`;
}
function readAsIndex(list: number[]): string {
  const early = () => list[FIRST[0]];
  attempt("read as an index", early);
  const FIRST = [1, 0];
  return String(early());
}
attempt("read 0", () => readInSwitch(0));
attempt("read 1", () => readInSwitch(1));
attempt("read after the declaration", readFromClosure);
attempt("read after the declaration", readFromFunction);
attempt("read after the declaration", () => readAsIndex([7, 8, 9]));
export {};
