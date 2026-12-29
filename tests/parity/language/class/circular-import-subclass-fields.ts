// Two modules import each other: the module of the parent constructs a class
// of the other module that extends it and has no constructor.
import { Child, Empty, Deep } from "./fixtures/circular_subclass/child.ts";
import { Parent, Other, arrow, plain } from "./fixtures/circular_subclass/parent.ts";
const p = (n: string, o: any) => console.log(n, o.constructor.name, JSON.stringify(o), o.p(), o.c?.());
for (let i = 0; i < 3; i++) {
  p("here", new Child()); p("parent", new Parent(i)); p("make", new Parent().make()); p("other", new Other().make(i));
  p("arrow", arrow()); p("plain", plain()); p("empty", new Other().empty(i)); p("deep", new Other().deep(i));
  p("empty here", new (Empty as any)(i)); p("deep here", new (Deep as any)(i));
}
