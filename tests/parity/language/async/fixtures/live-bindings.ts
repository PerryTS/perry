export class Tool { tag: any; constructor(tag: any) { this.tag = tag; } static make(x: any) { return ["first", x]; } }
export let call: any = (x: any, ...rest: any[]) => ["first", x, ...rest];
export let box: any = { v: 1, m(x: any) { return [this.v, x]; } };
export let Made: any = Tool;
export let tag: any = (parts: any, x: any) => ["first", x];
export let count = 1;
export let maybe: any = null;
let named: any = { m: (x: any) => ["first", x] };
export { named as renamed };
export function change() {
  call = (x: any, ...rest: any[]) => ["later", x, ...rest];
  box = { v: 2, m(x: any) { return [this.v, x]; } };
  Made = class { tag: any; constructor(x: any) { this.tag = ["later", x]; } static make(x: any) { return ["later", x]; } };
  tag = (parts: any, x: any) => ["later", x];
  count++;
  maybe = (x: any) => ["later", x];
  named = { m: (x: any) => ["later", x] };
  return "arg";
}
export function reset() {
  call = (x: any, ...rest: any[]) => ["first", x, ...rest];
  box = { v: 1, m(x: any) { return [this.v, x]; } };
  Made = Tool;
  tag = (parts: any, x: any) => ["first", x];
  count = 1;
  maybe = null;
  named = { m: (x: any) => ["first", x] };
}
