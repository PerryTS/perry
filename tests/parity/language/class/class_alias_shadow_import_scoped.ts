// A class declared inside a function with the same name as an import binding
// is a distinct class: neither takes the other's fields, methods or ctor.
import { X, Y } from "../../../fixtures/programs/_helpers/class_alias_shadow/xy.ts";

function f() { const X = class Z { z = 3; }; return new X(); }
function g() { class Y { w = 4; w2 = 5; hello(): string { return "local Y"; } } return new Y(); }
const Q = class X2 { q = 1; };
console.log(JSON.stringify([new X(), f(), new X(), g(), new Y(), new Q()]));
console.log(Object.keys(f()).join(","), Object.keys(new X()).join(","), Object.keys(g()).join(","), Object.keys(new Y()).join(","));
console.log(g().hello(), new Y().hello(), g().constructor.name, new Y().constructor.name);
console.log(g() instanceof Y, new Y() instanceof Y);
