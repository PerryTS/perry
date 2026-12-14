// #10821 row 3 -- object identity and surface for `perry/tui` handles.
import { state, useApp, useStdout, useFocusManager } from "perry/tui";
const s: any = state(1);
const app: any = useApp();
const so: any = useStdout();
const fm: any = useFocusManager();
console.log("types", typeof s.get, typeof s.set, typeof app.exit, typeof so.columns, typeof fm.focusNext);
// A dynamic read of a method value, then a call through it (the #8133 shape).
const g: any = s.get;
console.log("read-then-call", typeof g === "function");
s.set(42);
console.log("dynamic-set-then-get", s.get());
console.log("columns-positive", so.columns() > 0, so.rows() > 0);
// A foreign receiver is answered leniently, never read as an id of this kind:
// perry/tui is not WebIDL and node has no equivalent to copy a policy from.
console.log("foreign", s.get.call({}), app.exit.call({}));
