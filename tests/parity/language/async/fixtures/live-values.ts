export let text: any = "abc";
export const box: any = { o: { v: 1, m(x: any) { return [this.v, x]; } } };
export function change() {
  text = "xyz";
  box.o = { v: 2, m(x: any) { return ["later", this.v, x]; } };
  return 1;
}
export function reset() {
  text = "abc";
  box.o = { v: 1, m(x: any) { return [this.v, x]; } };
}
