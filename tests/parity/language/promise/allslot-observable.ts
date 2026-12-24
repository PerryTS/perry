// R-ALL-SLOT leaves the direct path whenever the spec's steps are observable:
// thenables, promise subclasses (Symbol.species, own constructor) and an own
// `then` must each be called exactly as the spec calls them (a compiled
// program cannot replace Promise.prototype.then or Promise.resolve). A throwing iterator
// rejects the result. Every case also mixes in a plain pending element.

const log: string[] = [];
const say = (s: string) => log.push(s);

function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function ticks(label: string, n: number) {
  let i = 0;
  const step = () => {
    say(label + i);
    if (++i < n) Promise.resolve().then(step);
  };
  Promise.resolve().then(step);
}

const wait = () => new Promise((r) => setTimeout(r, 5));

async function thenables() {
  const d = deferred<number>();
  const thenable = {
    then(res: (v: number) => void) {
      say("thenable.then called");
      res(5);
    },
  };
  const all = Promise.all([d.promise, thenable as any, 3]);
  all.then((v) => say("thenables " + v));
  ticks("a", 6);
  d.resolve(1);
  await all;
  await wait();
  say("--");
}

async function subclass() {
  class MyP<T> extends Promise<T> {
    static get [Symbol.species]() {
      say("species read");
      return Promise;
    }
    then(f?: any, r?: any): any {
      say("MyP.then");
      return super.then(f, r);
    }
  }
  const d = deferred<number>();
  const sub = new MyP<number>((r) => setTimeout(() => r(2), 0));
  const all = Promise.all([d.promise, sub]);
  all.then((v) => say("subclass elements " + v));
  d.resolve(1);
  await all;
  const viaSub = MyP.all([d.promise, Promise.resolve(4)]);
  say("MyP.all instanceof MyP " + (viaSub instanceof MyP));
  say("MyP.all result " + (await viaSub));
  await wait();
  say("--");
}

async function ownThenAndCtor() {
  const d = deferred<number>();
  const own = deferred<number>();
  (own.promise as any).then = function (f: any, r: any) {
    say("own then");
    return Promise.prototype.then.call(this, f, r);
  };
  const ctor = deferred<number>();
  (ctor.promise as any).constructor = function () {
    say("own constructor called");
  };
  const all = Promise.all([d.promise, own.promise, ctor.promise]);
  all.then(
    (v) => say("own " + v),
    (e) => say("own rejected " + (e && e.constructor && e.constructor.name)),
  );
  d.resolve(1);
  own.resolve(2);
  ctor.resolve(3);
  await wait();
  say("--");
}

async function throwingIterator() {
  const d = deferred<number>();
  const iter = {
    [Symbol.iterator]() {
      let i = 0;
      return {
        next() {
          i++;
          if (i === 1) return { value: d.promise, done: false };
          if (i === 2) return { value: 2, done: false };
          throw new Error("iter boom");
        },
        return() {
          say("iterator return called");
          return { done: true };
        },
      };
    },
  };
  const all = Promise.all(iter as any);
  all.then(
    (v) => say("iter fulfilled " + v),
    (e) => say("iter rejected " + e.message),
  );
  d.resolve(1);
  await wait();
  // A throwing next() after the pending element was attached: the element
  // settles later and its job runs against an already-rejected result.
  say("--");
}

async function generatorElements() {
  const d = deferred<number>();
  function* gen() {
    yield d.promise;
    yield 2;
    yield Promise.resolve(3);
  }
  const all = Promise.all(gen());
  all.then((v) => say("generator " + v));
  d.resolve(1);
  await all;
  await wait();
  say("--");
}

async function main() {
  await thenables();
  await subclass();
  await ownThenAndCtor();
  await throwingIterator();
  await generatorElements();
  console.log(log.join("\n"));
}

main();
