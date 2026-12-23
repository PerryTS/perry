// ECMA-262 14.7.4.4 CreatePerIterationEnvironment: a write a closure makes to
// its iteration's `j` is seen by the body after it, the test and the update.
// The loop stands in code outside every function body: a class field, a static
// field, a computed member name and a parameter default.

// Every loop collects "0:10 11:21 22:32": the write is kept, the next
// iteration starts from it, and each closure sees its own binding.
const report = (label: string, v: unknown) => console.log(label, JSON.stringify(v));

class Fields {
  instance = (() => {
    const seen: string[] = [];
    const later: (() => number)[] = [];
    for (let j = 0; j < 30; j++) {
      const bump = () => { j += 10; };
      const before = j;
      bump();
      seen.push(before + ":" + j);
      later.push(() => j);
    }
    return [seen.join(" "), later.map((f) => f())];
  })();

  static shared = (() => {
    const seen: string[] = [];
    const later: (() => number)[] = [];
    for (let j = 0; j < 30; j++) {
      const bump = () => { j += 10; };
      const before = j;
      bump();
      seen.push(before + ":" + j);
      later.push(() => j);
    }
    return [seen.join(" "), later.map((f) => f())];
  })();
}
report("field", new Fields().instance);
report("static field", Fields.shared);

const keys: unknown[] = [];
class Computed {
  [(() => {
    const seen: string[] = [];
    const later: (() => number)[] = [];
    for (let j = 0; j < 30; j++) {
      const bump = () => { j += 10; };
      const before = j;
      bump();
      seen.push(before + ":" + j);
      later.push(() => j);
    }
    keys.push([seen.join(" "), later.map((f) => f())]);
    return "method";
  })()]() {
    return 1;
  }

  static [(() => {
    const seen: string[] = [];
    for (let j = 0; j < 30; j++) {
      const bump = () => { j += 10; };
      const before = j;
      bump();
      seen.push(before + ":" + j);
    }
    keys.push(seen.join(" "));
    return "field";
  })()] = 2;
}
report("computed name", keys);
report("computed members", [(new Computed() as any).method(), (Computed as any).field]);

function fromDefault(
  v = (() => {
    const seen: string[] = [];
    const later: (() => number)[] = [];
    for (let j = 0; j < 30; j++) {
      const bump = () => { j += 10; };
      const before = j;
      bump();
      seen.push(before + ":" + j);
      later.push(() => j);
    }
    return [seen.join(" "), later.map((f) => f())];
  })(),
) {
  return v;
}
report("function default", fromDefault());

class Defaults {
  value: unknown;
  constructor(
    v = (() => {
      const seen: string[] = [];
      for (let j = 0; j < 30; j++) {
        const bump = () => { j += 10; };
        const before = j;
        bump();
        seen.push(before + ":" + j);
      }
      return seen.join(" ");
    })(),
  ) {
    this.value = v;
  }
  method(
    v = (() => {
      const seen: string[] = [];
      for (let j = 0; j < 30; j++) {
        const bump = () => { j += 10; };
        const before = j;
        bump();
        seen.push(before + ":" + j);
      }
      return seen.join(" ");
    })(),
  ) {
    return v;
  }
}
report("constructor default", new Defaults().value);
report("method default", new Defaults().method());

const arrowDefault = (
  v = (() => {
    const seen: string[] = [];
    for (let j = 0; j < 30; j++) {
      const bump = () => { j += 10; };
      const before = j;
      bump();
      seen.push(before + ":" + j);
    }
    return seen.join(" ");
  })(),
) => v;
report("arrow default", arrowDefault());
