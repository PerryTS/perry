// A sloppy function aliases its parameters and `arguments`: a store into a
// target changes the source of the next pull.
function f(a, b) { [b, a] = arguments; return a + "," + b; }
function g(a, b) { var [b, a] = arguments; return a + "," + b; }
function h(a, b) { [b = 9, a = 8] = arguments; return a + "," + b; }
console.log(f(1, 2), g(1, 2), h(1, 2), h(undefined, 2));
