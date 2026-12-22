export function fn() {}
(fn as any).prop = function (this: unknown, ...xs: number[]) {
  return `${this === fn} ${xs.join(",")}`;
};
export function helper(this: unknown, x: number) {
  return `${this === undefined} ${x}`;
}
