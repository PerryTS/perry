// `atof` reads the elements themselves: the bytes of one element spell a number.
declare function atof(data: number[] | undefined): number;

function text(digits: string): number[] {
  const bytes = new Uint8Array(8);
  for (let i = 0; i < digits.length; i++) bytes[i] = digits.charCodeAt(i);
  return [new Float64Array(bytes.buffer)[0]!];
}

// The number parameter gives the function a body for other callers, where the
// array is not proven to be one.
function read(tag: number, data: number[]): number {
  return atof(data) + (tag === 0 ? 0 : 0);
}

console.log(atof(text("42")));
console.log(read(0, text("42.5")));
console.log(read("x" as any, text("-7")));

// An array that has moved to a larger store, and one that lost its first element.
const grown = text("19");
for (let i = 0; i < 100; i++) grown.push(i);
console.log(read("x" as any, grown));
grown.unshift(text("23")[0]!);
grown.shift();
console.log(read("x" as any, grown));

try {
  read("x" as any, "42" as any);
} catch (e) {
  console.log((e as Error).name);
}
