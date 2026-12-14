// Regression test for #4926 (source bug behind the #4898 SIGBUS): a boxed (closure-captured +
// mutated) variable read or written on a control-flow path where its `let` initializer never
// executed must be DEFINED behavior.
function readSkipped(c: number): any {
  switch (c) {
    case 1:
      let x: any = 5;
      const inc = () => {
        x = x + 1;
      };
      inc();
      return x;
    case 2:
      return typeof x;
  }
  return "none";
}
console.log(readSkipped(2));
console.log(readSkipped(1));
console.log(readSkipped(3));

function writeSkipped(c: number): any {
  switch (c) {
    case 1:
      let y: any = 5;
      const incY = () => {
        y = y + 1;
      };
      incY();
      return y;
    case 2:
      y = 99;
      return typeof y;
  }
  return "none";
}
console.log(writeSkipped(2));
console.log(writeSkipped(1));
