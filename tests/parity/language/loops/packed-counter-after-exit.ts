// A counted array loop that starts on packed numbers and meets a value that
// is no number goes on at the same index in the ordinary loop.

function bump(arr: number[]): void {
  for (let i = 0; i < arr.length; i++) arr[i] = arr[i] + 1;
}

function copyFrom(dst: number[], src: number[]): void {
  for (let i = 0; i < dst.length; i++) dst[i] = src[i];
}

function addAll(arr: number[], step: number): number {
  let sum = 0;
  for (let i = 0; i < arr.length; i++) {
    sum = sum + arr[i];
    arr[i] = arr[i] + step;
  }
  return sum;
}

function indexOf(arr: number[], wanted: number): number {
  let at = -1;
  for (let i = 0; i < arr.length; i++) {
    if (arr[i] === wanted) {
      at = i;
      break;
    }
  }
  return at;
}

function untyped(values: unknown[]): number[] {
  return values as number[];
}

const numbers: number[] = [];
for (let n = 0; n < 100; n++) numbers.push(n * 1.5);
bump(numbers);
console.log(numbers[0], numbers[99], indexOf(numbers, 31), indexOf(numbers, -1));
console.log(addAll(numbers, 1), numbers[5]);

const strings = [1, 2, 3];
console.log(addAll(strings, untyped(["x"])[0]), JSON.stringify(strings));

const mixed = untyped([1, 2, "three", 4]);
bump(mixed);
console.log(JSON.stringify(mixed));

const holes = [1, 2, 3, 4, 5];
delete holes[2];
bump(holes);
console.log(JSON.stringify(holes));

const target = [0, 0, 0, 0, 0, 0];
copyFrom(target, untyped([1, 2, 3, "four", 5]));
console.log(JSON.stringify(target));

const empty: number[] = [];
bump(empty);
console.log(empty.length);
