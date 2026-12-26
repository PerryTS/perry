// `this.items.push(x)` reads `this.items` before it runs the argument, with the
// result used and as a statement: an argument that assigns the field leaves the
// element in the first array and the field with the second. Each form has a
// class of its own.
const next = () => [9, 8, 7];

class Call {
  items: number[];
  constructor(items: number[]) {
    this.items = items;
  }
  reset() {
    this.items = next();
    return 5;
  }
  run() {
    return this.items.push(this.reset());
  }
}

class Getter {
  items: number[];
  constructor(items: number[]) {
    this.items = items;
  }
  reset() {
    this.items = next();
    return 5;
  }
  get assigned() {
    return this.reset();
  }
  run() {
    return this.items.push(this.assigned);
  }
}

class Assignment {
  items: number[];
  constructor(items: number[]) {
    this.items = items;
  }
  reset() {
    this.items = next();
    return 5;
  }
  run() {
    return this.items.push((this.items = next()).length);
  }
}

class Template {
  items: number[];
  constructor(items: number[]) {
    this.items = items;
  }
  reset() {
    this.items = next();
    return 5;
  }
  run() {
    return this.items.push(`${{ toString: () => String(this.reset()) }}`.length);
  }
}

class Addition {
  items: number[];
  constructor(items: number[]) {
    this.items = items;
  }
  reset() {
    this.items = next();
    return 5;
  }
  run() {
    return this.items.push(+{ valueOf: () => this.reset() } + 1);
  }
}

class Nested {
  items: number[];
  constructor(items: number[]) {
    this.items = items;
  }
  reset() {
    this.items = next();
    return 5;
  }
  run() {
    return this.items.push(this.items.push(this.reset()));
  }
}

class Arrow {
  items: number[];
  constructor(items: number[]) {
    this.items = items;
  }
  reset() {
    this.items = next();
    return 5;
  }
  run() {
    return [1].map(() => this.items.push(this.reset()))[0];
  }
}

class Condition {
  items: number[];
  constructor(items: number[]) {
    this.items = items;
  }
  reset() {
    this.items = next();
    return 5;
  }
  run() {
    return this.items.push(this.reset()) > 3 ? "long" : "short";
  }
}

class Several {
  items: number[];
  constructor(items: number[]) {
    this.items = items;
  }
  reset() {
    this.items = next();
    return 5;
  }
  run() {
    return this.items.push(1, this.reset(), 2);
  }
}

class Constant {
  items: number[];
  constructor(items: number[]) {
    this.items = items;
  }
  reset() {
    this.items = next();
    return 5;
  }
  run() {
    return this.items.push(5);
  }
}

class InConstructor {
  items: number[];
  length: number;
  constructor(items: number[]) {
    this.items = items;
    this.length = this.items.push(this.reset());
  }
  reset() {
    this.items = next();
    return 5;
  }
}

class Statement {
  items: number[];
  constructor(items: number[]) {
    this.items = items;
  }
  reset() {
    this.items = next();
    return 5;
  }
  run() {
    this.items.push(this.reset());
  }
}

class StatementInConstructor {
  items: number[];
  constructor(items: number[]) {
    this.items = items;
    this.items.push(this.reset());
  }
  reset() {
    this.items = next();
    return 5;
  }
}

const starts: Record<string, () => number[]> = {
  short: () => [3, 1, 2],
  empty: () => [],
  long: () => Array.from({ length: 40 }, (_, i) => i),
};
type Form = (items: number[]) => [unknown, { items: number[] }];
const forms: Record<string, Form> = {
  call(items) {
    const box = new Call(items);
    return [box.run(), box];
  },
  getter(items) {
    const box = new Getter(items);
    return [box.run(), box];
  },
  assignment(items) {
    const box = new Assignment(items);
    return [box.run(), box];
  },
  template(items) {
    const box = new Template(items);
    return [box.run(), box];
  },
  addition(items) {
    const box = new Addition(items);
    return [box.run(), box];
  },
  nested(items) {
    const box = new Nested(items);
    return [box.run(), box];
  },
  arrow(items) {
    const box = new Arrow(items);
    return [box.run(), box];
  },
  condition(items) {
    const box = new Condition(items);
    return [box.run(), box];
  },
  several(items) {
    const box = new Several(items);
    return [box.run(), box];
  },
  constant(items) {
    const box = new Constant(items);
    return [box.run(), box];
  },
  inConstructor(items) {
    const box = new InConstructor(items);
    return [box.length, box];
  },
  statement(items) {
    const box = new Statement(items);
    box.run();
    return [0, box];
  },
  statementInConstructor(items) {
    const box = new StatementInConstructor(items);
    return [0, box];
  },
};
for (const start of Object.keys(starts)) {
  for (const name of Object.keys(forms)) {
    const items = starts[start]();
    const [result, box] = forms[name](items);
    console.log(name, start, JSON.stringify([result, items, box.items]));
  }
}

// One call at the top level, where a short method is inlined.
class Short {
  items: number[];
  constructor(items: number[]) {
    this.items = items;
  }
  reset() {
    this.items = next();
    return 5;
  }
  run() {
    this.items.push(this.reset());
  }
}
const first = [3, 1, 2];
const short = new Short(first);
short.run();
console.log("inlined statement", JSON.stringify([first, short.items]));

// A young array across an argument that allocates and may assign the field.
class Rows {
  rows: unknown[] = [];
  fill(round: number) {
    const parts: unknown[] = [];
    for (let i = 0; i < 300; i++) parts.push({ i, text: "part" + i });
    if (round % 2) this.rows = parts;
    return { round, count: parts.length };
  }
  add(round: number) {
    return this.rows.push(this.fill(round));
  }
}
let wrong = 0;
for (let round = 0; round < 400; round++) {
  const holder = new Rows();
  const before = holder.rows;
  for (let i = 0; i < round % 9; i++) before.push(i);
  const length = holder.add(round);
  const last = before[before.length - 1] as { round: number; count: number };
  if (length !== before.length || last.round !== round || last.count !== 300) wrong++;
  if (round % 2 ? holder.rows.length !== 300 : holder.rows !== before) wrong++;
}
console.log("wrong", wrong);
