// Iterating an array reads Array.prototype[Symbol.iterator], and next and
// return of the array iterator. A program can give one array, a subclass or an
// iterator members of its own, or extend the prototypes with other keys; the
// arrays beside it iterate as before. The same functions run before and after
// each change, so an answer remembered from an earlier array would show.
const pattern = (p: any) => {
  const [a, b] = p;
  return [a, b];
};
const all = (p: any) => {
  const out: unknown[] = [pattern(p)];
  for (const x of p) {
    out.push(x);
    if (out.length > 3) break;
  }
  const [first, ...rest] = p;
  out.push([...p], Array.from(p), first, rest, [...new Set(p)], [...new Map([p]).keys()]);
  return out;
};
const show = (name: string, ...v: unknown[]) => console.log(name, JSON.stringify(v));
for (let i = 0; i < 50; i++) pattern([1, 2]);

show("plain", all([1, 2]), all([]), all([1]), all([, 2]), all(Object.freeze([3, 4])), all("a,b".split(",")));
for (const bad of [null, undefined, 5, {}]) {
  try {
    pattern(bad);
    show("no error");
  } catch (e) {
    show("error", (e as Error).constructor.name);
  }
}

const own: any = [1, 2];
own[Symbol.iterator] = function* () {
  yield "x";
  yield "y";
};
show("own iterator", pattern(own), [...own], pattern([1, 2]));
delete own[Symbol.iterator];
show("own iterator deleted", pattern(own));
let reads = 0;
const getter: any = [1, 2];
Object.defineProperty(getter, Symbol.iterator, {
  get() {
    reads++;
    return Array.prototype.values;
  },
});
show("own getter", pattern(getter), reads);
const named: any = [1, 2];
named.name = "n";
show("own other key", all(named));

const linked: any = [1, 2];
Object.setPrototypeOf(linked, {
  __proto__: Array.prototype,
  *[Symbol.iterator]() {
    yield "l";
    yield "m";
  },
});
show("relinked", pattern(linked), pattern([1, 2]));
const bare: any = [1, 2];
Object.setPrototypeOf(bare, null);
try {
  show("no prototype", pattern(bare));
} catch (e) {
  show("no prototype", (e as Error).constructor.name);
}

class Own extends Array {
  *[Symbol.iterator](): any {
    yield "s";
    yield "t";
  }
}
class Late extends Array {}
const late = Late.from([1, 2]);
show("subclass", pattern(Own.from([1, 2])), pattern(late), [...late]);
(Late.prototype as any)[Symbol.iterator] = function* () {
  yield "late";
};
show("subclass written later", pattern(late), pattern([1, 2]));

const it: any = [1, 2][Symbol.iterator]();
it.next = () => ({ done: true, value: undefined });
show("own next", [...it]);
const closing: any = [1, 2].values();
let closed = 0;
closing.return = () => {
  closed++;
  return {};
};
const [x] = closing;
show("own return", x, closed);
for (const y of [3, 4].entries()) {
  show("entries", y);
  break;
}

// Polyfills: other keys on the prototypes that iteration reads.
Object.defineProperty(Array.prototype, "mine", {
  value(this: unknown[]) {
    return this.length;
  },
  configurable: true,
});
(Array.prototype as any).other = 1;
show("array polyfill", ([1, 2] as any).mine(), all([1, 2]));
show("own iterator removed, after the polyfill", all([1, 2]), pattern(own));

const grown = [1, undefined, 3];
const grow = (p: any) => {
  const [a, b = (p.push(9), 7), c] = p;
  return [a, b, c, p.length];
};
show("pushed inside the pattern", grow(grown));
try {
  const [z = (() => {
    throw new RangeError("mid");
  })()] = [undefined, 1];
  show("no error", z);
} catch (e) {
  show("thrown inside the pattern", (e as Error).message);
}
