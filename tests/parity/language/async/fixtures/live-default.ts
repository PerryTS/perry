let value: any = { v: 1, m(x: any) { return [this.v, x]; } };
let fn: any = (x: any) => ["first", x];
export { value as default, fn };
export function changeDefault() {
  value = { v: 2, m(x: any) { return [this.v, x]; } };
  fn = (x: any) => ["later", x];
  return "arg";
}
export function resetDefault() {
  value = { v: 1, m(x: any) { return [this.v, x]; } };
  fn = (x: any) => ["first", x];
}
