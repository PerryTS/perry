// R-INT-CELL and -0: a cell that may hold an observed -0 stays a Number
// cell; one whose every use is `| 0` may be an int cell.
function make(x: number) {
  let c = 0;
  let z = 0;
  const flip = () => {
    c = -x;
    z = -x;
  };
  const sign = () => Object.is(c, -0);
  const bits = () => z | 0;
  return { flip, sign, bits };
}
const a = make(0), b = make(5);
a.flip();
b.flip();
console.log(a.sign(), b.sign(), a.bits(), b.bits(), 1 / (a.bits() as number));
