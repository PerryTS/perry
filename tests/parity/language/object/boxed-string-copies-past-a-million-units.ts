// A copy of a String object asks for each key once, whatever its length.
const long = "x".repeat(2 ** 20 + 1);
const { length, ...rest }: any = Object(long);
console.log(length, rest[0], rest[2 ** 20], rest[2 ** 20 + 1], Object.keys(rest).length);
const { 1: second, ...fromPrimitive }: any = long;
console.log(second, 1 in fromPrimitive, fromPrimitive[2 ** 20]);

const text = "añ😀b".repeat(5000);
const spread: any = { ...Object(text) };
console.log(Object.keys(spread).length === text.length, spread[1], spread[text.length - 1]);
const assigned: any = Object.assign({ first: 1 }, Object(text));
console.log(assigned.first, assigned[0], Object.keys(assigned).length === text.length + 1);
const described: any = Object.getOwnPropertyDescriptors(Object(text.slice(0, 10000)));
console.log(described.length.value, described[9999].writable, described[9999].enumerable);
