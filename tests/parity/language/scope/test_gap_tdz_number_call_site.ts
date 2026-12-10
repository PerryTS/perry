// A function reads a module const declared after it, so the read of `number`
// in `number(self)` carries a dead-zone check that starts where the call
// does. The facts prove the call a Number; the check is no call of the
// program and takes no part of that proof (check mode: no false proof).
const hash = (self: unknown): number => {
  switch (typeof self) {
    case "number":
      return number(self);
    case "string":
      return string(self);
  }
  return 1;
};
const optimize = (n: number) => (n & 0xbfffffff) | ((n >>> 1) & 0x40000000);
const number = (n: number) => {
  const h = n | 0;
  if (h === n) return optimize(h);
  return 7;
};
const string = (s: string) => {
  let h = 5381;
  for (let i = 0; i < s.length; i++) h = (Math.imul(h, 33) ^ s.charCodeAt(i)) | 0;
  return optimize(h);
};
console.log(hash(5), hash(2.5), hash("abc"), hash(null));
