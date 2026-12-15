// Child's parent `Base` is not exported; an importer may declare its own `Base`.
class Base {
  a = 1;
  b = "two";
  m() { return "defs.Base.m"; }
}
export class Child extends Base { c = 3; }
