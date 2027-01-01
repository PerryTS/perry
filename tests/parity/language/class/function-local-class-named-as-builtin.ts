// A class of a function may have the name of a built-in. Outside that function
// `extends` still means the built-in, and its constructor runs.
function anonymousError() {
  const Error = class {
    tag = "local-error";
  };
  class Shadowed extends Error {
    constructor() {
      super();
    }
  }
  return new Shadowed();
}
function namedSet() {
  const Set = class Set {
    tag = "local-set";
  };
  return new Set();
}
function anonymousMap() {
  const Map = class {
    tag = "local-map";
  };
  return new Map();
}
console.log(anonymousError().tag, namedSet().tag, anonymousMap().tag);
console.log(namedSet().constructor.name, anonymousMap().constructor.name);

class Boom extends Error {
  constructor(message: string) {
    super(message);
  }
}
console.log(new Boom("kaboom").message, new Boom("x") instanceof Error);

class Bag extends Set<string> {
  constructor() {
    super();
    this.add("a");
  }
}
class Table extends Map<string, number> {
  constructor() {
    super();
    this.set("a", 1);
  }
}
console.log(new Bag().size, new Table().get("a"), new Map([[1, 2]]).size);
