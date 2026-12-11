// A function that reads only `arguments.length` (R-ARGC, #16445) sees the
// real argument count on every entry, also when its module has enough
// callables to lower them on parallel workers (64+): the decorator shape of
// VS Code's createDecorator, held as a value (own property + Map) and called
// through a forwarding arrow.
const __decorateParam = (index: any, decorator: any) => (target: any, key: any) =>
  decorator(target, key, index);

const serviceIds = new Map<string, any>();
function createDecorator(serviceId: string): any {
  if (serviceIds.has(serviceId)) return serviceIds.get(serviceId);
  const id: any = function (target: any, key: any, index: any) {
    if (arguments.length !== 3) {
      throw new Error("@" + serviceId + "-decorator can only be used to decorate a parameter");
    }
    target.deps = (target.deps || []).concat([String(id) + ":" + index]);
  };
  id.toString = () => serviceId;
  serviceIds.set(serviceId, id);
  return id;
}

function check(label: string, f: () => any): void {
  try {
    console.log(label, f());
  } catch (e: any) {
    console.log(label, "threw", e.message);
  }
}

const IA = createDecorator("a");
const target: any = {};
check("decorateParam", () => {
  __decorateParam(0, IA)(target, undefined);
  __decorateParam(1, createDecorator("b"))(target, undefined);
  return target.deps.join(",");
});
check("short", () => IA({}, undefined));
check("long", () => IA({}, undefined, 0, 1));

const count: any = function (a: any, b: any) {
  return arguments.length;
};
count.tag = 1;
const held = new Map<string, any>([["c", count]]);
const c = held.get("c");
const forward = (x: any, y: any, z: any) => c(x, y, z);
check("forward", () => forward(1, 2, 3));
check("fewer", () => c(1));
check("more", () => c(1, 2, 3, 4));
check("none", () => c());
check("call", () => c.call(null, 1, 2, 3));
check("apply", () => c.apply(null, [1, 2, 3, 4, 5]));
check("bind", () => c.bind(null, 9)(1, 2));
check("method", () => ({ m: c }).m(1, 2, 3));
check("map", () => [7, 8].map(c).join(","));
check("reflect", () => Reflect.apply(c, null, [1, 2]));
check("spread", () => c(...[1, 2, 3, 4, 5, 6]));
check("new", () => {
  let seen = -1;
  const K: any = function (this: any, a: any) {
    seen = arguments.length;
  };
  new K(1, 2, 3);
  return seen;
});

// Enough callables that the module lowers them on workers.
const pads: Array<(x: number) => number> = [
  (x: number) => x + 1,
  (x: number) => x + 2,
  (x: number) => x + 3,
  (x: number) => x + 4,
  (x: number) => x + 5,
  (x: number) => x + 6,
  (x: number) => x + 7,
  (x: number) => x + 8,
  (x: number) => x + 9,
  (x: number) => x + 10,
  (x: number) => x + 11,
  (x: number) => x + 12,
  (x: number) => x + 13,
  (x: number) => x + 14,
  (x: number) => x + 15,
  (x: number) => x + 16,
  (x: number) => x + 17,
  (x: number) => x + 18,
  (x: number) => x + 19,
  (x: number) => x + 20,
  (x: number) => x + 21,
  (x: number) => x + 22,
  (x: number) => x + 23,
  (x: number) => x + 24,
  (x: number) => x + 25,
  (x: number) => x + 26,
  (x: number) => x + 27,
  (x: number) => x + 28,
  (x: number) => x + 29,
  (x: number) => x + 30,
  (x: number) => x + 31,
  (x: number) => x + 32,
  (x: number) => x + 33,
  (x: number) => x + 34,
  (x: number) => x + 35,
  (x: number) => x + 36,
  (x: number) => x + 37,
  (x: number) => x + 38,
  (x: number) => x + 39,
  (x: number) => x + 40,
  (x: number) => x + 41,
  (x: number) => x + 42,
  (x: number) => x + 43,
  (x: number) => x + 44,
  (x: number) => x + 45,
  (x: number) => x + 46,
  (x: number) => x + 47,
  (x: number) => x + 48,
  (x: number) => x + 49,
  (x: number) => x + 50,
  (x: number) => x + 51,
  (x: number) => x + 52,
  (x: number) => x + 53,
  (x: number) => x + 54,
  (x: number) => x + 55,
  (x: number) => x + 56,
  (x: number) => x + 57,
  (x: number) => x + 58,
  (x: number) => x + 59,
  (x: number) => x + 60,
  (x: number) => x + 61,
  (x: number) => x + 62,
  (x: number) => x + 63,
  (x: number) => x + 64,
  (x: number) => x + 65,
  (x: number) => x + 66,
  (x: number) => x + 67,
  (x: number) => x + 68,
  (x: number) => x + 69,
  (x: number) => x + 70,
];
let sum = 0;
for (const pad of pads) sum += pad(1);
console.log("pads", pads.length, sum);
