interface Thing { extra?: number }
class Thing { n = 3; }
type Kind = "a" | "b";
const Kind = { a: "a", b: "b" } as const;
type make = string;
function make(kind: Kind) { return new Thing().n + kind; }
export default Thing;
export { Kind, make };
