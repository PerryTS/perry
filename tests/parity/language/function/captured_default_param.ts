// A defaulted parameter that a closure captures: `undefined` reaches the
// binding at entry, and the default replaces it before anything else reads it.
function captured(n: number = 42): () => number {
  return () => n;
}
console.log("missing:", captured()());
console.log("undefined:", captured(undefined)());
console.log("passed:", captured(99)());

const arrow = (n: number = 7) => () => n;
console.log("arrow:", arrow()(), arrow(2)());

function counter(n: number = 10): () => number {
  return () => ++n;
}
const counted = counter();
counted();
console.log("written by the closure:", counted(), counter(1)());

function bits(n: number = 5): () => number {
  n = (n + 1) | 0;
  return () => {
    n = (n + 1) | 0;
    return n;
  };
}
console.log("written by both:", bits()(), bits(20)());

class Box {
  size: number;
  constructor(size: number = 3) {
    this.size = [1, 2].map(() => size)[1];
  }
  scaled(by: number = 4): () => number {
    return () => this.size * by;
  }
  static of(n: number = 8): () => number {
    return () => n;
  }
}
console.log("class:", new Box().scaled()(), new Box(5).scaled(2)(), Box.of()(), Box.of(1)());

function later(a: number = 1, b: number = a + 1): () => number {
  return () => a * 100 + b;
}
console.log("default from a parameter:", later()(), later(3)(), later(undefined, 9)());
