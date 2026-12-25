import { early } from "./redeclared-exports-user.ts";
export var box = { v: 1, m(x) { return [this.v, x]; } };
export var call = (x) => ["first", x];
export const result = early();
var box = { v: 2, m(x) { return [this.v, x]; } };
if (box.v) {
  var call = (x) => ["later", x];
}
