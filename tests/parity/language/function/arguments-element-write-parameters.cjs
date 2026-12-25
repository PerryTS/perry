// A write of `arguments[i]` changes the parameter only in a sloppy function
// with a simple parameter list (the mapped object, ECMA-262 10.4.4). With a
// default in the list the object is unmapped and the parameter keeps its value.
class Old { tag() { return "old"; } }
class New { tag() { return "new"; } }
// simple list, written in the body: the parameter follows
function inBody(a) { arguments[0] = new New(); return a.tag(); }
// written in a default: unmapped, the parameter keeps the argument
function inDefault(a, b = (arguments[0] = new New())) { return a.tag() + arguments[0].tag(); }
// a default elsewhere in the list, written in the body: unmapped
function besideDefault(a, b = 1) { arguments[0] = new New(); return a.tag() + arguments[0].tag(); }
console.log(inBody(new Old()), inDefault(new Old()), besideDefault(new Old()));
