// `super[key]` with a key that is not a literal looks in the parent's
// prototype or in the parent itself by the member it stands in, not by the
// member around the class.
const key: any = ["name1"][0];
const list: any = ["list"][0];

class Base {
  static name1 = "static side";
  static list(a: any): any {
    return `static ${a}`;
  }
  get name1(): any {
    return "instance side";
  }
  list(a: any): any {
    return `instance ${a}`;
  }
}

// A static block is a static member.
class Block extends Base {
  static got: any[] = [];
  static #hidden: any = "h";
  static {
    this.got.push(super[list as "list"](1), super[key as "name1"], super.list(2));
    const inner = () => super[list as "list"](3);
    this.got.push(inner(), this.#hidden);
  }
  static {
    for (const n of [4, 5]) this.got.push(super[list as "list"](n));
  }
}
console.log(Block.got.join("; "));

const show = (o: any) => [o.field, o.read, o.made, o.hidden()].join("; ");
const make = (Parent: any) =>
  class extends Parent {
    field: any = super[list as "list"]("field");
    read: any = super[key as "name1"];
    #own: any = super[list as "list"]("private");
    made: any;
    constructor() {
      super();
      this.made = super[list as "list"]("constructor");
    }
    hidden(): any {
      return this.#own;
    }
  };

class Outer {
  static declared(): any {
    class Inner extends Base {
      field: any = super[list as "list"]("field");
      read: any = super[key as "name1"];
      #own: any = super[list as "list"]("private");
      made: any;
      constructor() {
        super();
        this.made = super[list as "list"]("constructor");
      }
      hidden(): any {
        return this.#own;
      }
    }
    return show(new Inner());
  }
  static expression(): any {
    return show(new (class extends Base {
      field: any = super[list as "list"]("field");
      read: any = super[key as "name1"];
      made: any = super[list as "list"]("made");
      hidden(): any {
        return super[list as "list"]("method");
      }
    })());
  }
  static fromBlock: any;
  static {
    class Inner extends Base {
      field: any = super[list as "list"]("in a block");
    }
    this.fromBlock = new Inner().field;
  }
  instance(): any {
    class Inner extends Base {
      static got: any;
      static {
        this.got = super[list as "list"]("block");
      }
      static method(): any {
        return super[list as "list"]("method");
      }
    }
    return [Inner.got, Inner.method()].join("; ");
  }
  // The flag of the outer member is back after the class.
  static after(): any {
    class Inner extends Base {
      field: any = super[list as "list"](0);
    }
    class Next extends Base {
      static got: any;
      static {
        this.got = [new Inner().field, super[list as "list"]("after")].join("; ");
      }
    }
    return Next.got;
  }
}
console.log(Outer.declared());
console.log(Outer.expression());
console.log(Outer.fromBlock);
console.log(new Outer().instance());
console.log(Outer.after());
console.log(show(new (make(Base) as any)()));

// Static fields, and private methods and accessors.
class Private extends Base {
  static made: any = super[list as "list"]("field");
  static #own: any = super[list as "list"]("private field");
  static #method(): any {
    return super[list as "list"]("private method");
  }
  static get #value(): any {
    return super[key as "name1"];
  }
  static set #value(v: any) {
    this.made = super[list as "list"](v);
  }
  static all(): any {
    const before = [this.made, this.#own, this.#method(), this.#value];
    this.#value = "private setter";
    return [...before, this.made].join("; ");
  }
}
console.log(Private.all());

class Around {
  static run(): any {
    class Inner extends Base {
      made: any;
      #method(): any {
        return super[list as "list"]("private method");
      }
      get #value(): any {
        return super[key as "name1"];
      }
      set #value(v: any) {
        this.made = super[list as "list"](v);
      }
      all(): any {
        this.#value = "private setter";
        return [this.#method(), this.#value, this.made].join("; ");
      }
    }
    return new Inner().all();
  }
  static expression(): any {
    return new (class extends Base {
      #method(): any {
        return super[list as "list"]("private method");
      }
      all(): any {
        return this.#method();
      }
    })().all();
  }
}
console.log(Around.run());
console.log(Around.expression());

// A class inside a member that uses `super` itself: its private members look
// in their own parent.
class Other {
  static name1 = "other static side";
  get name1(): any {
    return "other instance side";
  }
  list(a: any): any {
    return `other ${a}`;
  }
}
class Uses extends Other {
  run(): any {
    class Inner extends Base {
      #method(): any {
        return super.list("method");
      }
      #late(): any {
        return () => [super.list("arrow"), super.name1, super[list as "list"]("key")].join("; ");
      }
      get #value(): any {
        return super.name1;
      }
      set #value(v: any) {
        this.made = super.list(v);
      }
      *#steps(): any {
        yield super.list("generator");
      }
      static #own(): any {
        return [super.list("static"), super.name1].join("; ");
      }
      made: any;
      all(): any {
        this.#value = "setter";
        return [this.#method(), this.#late()(), this.#value, this.made, ...this.#steps(), Inner.#own()].join("; ");
      }
    }
    return [super.list("own"), new Inner().all(), super.name1].join("; ");
  }
}
console.log(new Uses().run());
