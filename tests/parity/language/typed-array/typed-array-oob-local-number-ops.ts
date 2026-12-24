// An out-of-range read of a local Uint8Array / Buffer is `undefined`; a
// numeric operator applies ToNumber to it, so the result is NaN, never
// `undefined` (`2 + u8[7]`) and never an integer (`u8[7] % 3`).
function local(): void {
  const u8 = new Uint8Array(4);
  u8[0] = 5;
  console.log("add", 2 + u8[7], u8[7] + 2, 2 + u8[0]);
  console.log("rem", u8[7] % 3, u8[0] % 3);
  console.log("mix", u8[7] - 1, u8[7] * 2, u8[7] / 2, u8[7] < 1, u8[7] >= 0);
  console.log("value", u8[7], typeof u8[7], u8[7] === undefined, "" + u8[7]);
}
function buffer(): void {
  const b = Buffer.alloc(3, 9);
  console.log("buf", 2 + b[7], b[7] % 3, 2 + b[1], b[1] % 4);
}
function variable(k: number): void {
  const u8 = new Uint8Array([1, 2, 3]);
  console.log("var", k, 2 + u8[k], u8[k] % 3);
}
local();
buffer();
variable(1);
variable(7);
variable(-1);
