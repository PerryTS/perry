// In a program that gives an array its own iterator, a spread call of a local
// asks before it reads its parameters from the array: the own iterator is
// used, and other arrays are read as before.
const two = (a?: any, b?: any): string => `${String(a)}|${String(b)}`;
const own: any = [1, 2];
own[Symbol.iterator] = function* () {
  yield "own";
};
const plain: any[] = [1, 2, 3];
console.log(two(...own), two(0, ...own), two(...plain), two(0, ...plain));
export {};
