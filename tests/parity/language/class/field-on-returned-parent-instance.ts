// A parent constructor that returns another object makes it the `this` of the
// subclass, whose fields are defined there, whatever class that object has.
class Parent {
  x = 1;
  constructor(other?: any) {
    if (other) return other;
  }
}
class Child extends Parent {
  y = 2;
}
class Sibling extends Parent {
  z = 3;
}
class Grandchild extends Child {
  w = 4;
}
const show = (label: string, make: () => any) => {
  const object = make();
  console.log(label, JSON.stringify(object), Object.keys(object).join(), object.y, "y" in object,
    Object.getPrototypeOf(object).constructor.name);
};
show("parent", () => new Child(new Parent()));
show("sibling", () => new Child(new Sibling()));
show("same class", () => new Child(new Child()));
show("subclass", () => new Child(new Grandchild()));
show("plain object", () => new Child({ q: 1 }));
show("not replaced", () => new Child());
show("two levels, parent", () => new Grandchild(new Parent()));
show("two levels, middle", () => new Grandchild(new Child()));
show("two levels, sibling", () => new Grandchild(new Sibling()));
show("two levels, not replaced", () => new Grandchild());

const shared = new Parent();
new Child(shared);
show("used twice", () => new Sibling(shared));

function inLoop(count: number) {
  let sum = 0;
  for (let i = 0; i < count; i++) {
    const object: any = new Child(i % 2 ? new Sibling() : undefined);
    sum += object.x * 100 + object.y * 10 + (object.z ?? 0);
  }
  return sum;
}
console.log(inLoop(1000));

// The same with a written constructor, and with a class of three fields.
class Written extends Child {
  a = 5;
  b = 6;
  c = this.a + this.b;
  constructor(other?: any) {
    super(other);
    this.a = 7;
  }
}
class Last extends Written {
  d = 8;
}
show("written, parent", () => new Written(new Parent()));
show("written, sibling", () => new Written(new Sibling()));
show("written, middle", () => new Written(new Child()));
show("last, middle", () => new Last(new Written()));
show("last, parent", () => new Last(new Child()));
show("last, not replaced", () => new Last());
