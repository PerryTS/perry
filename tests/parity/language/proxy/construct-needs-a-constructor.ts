// A Proxy has [[Construct]] only when its target has it, with or without a trap.
const trap = { construct() { return { made: 1 }; } };
const targets: Record<string, any> = {
  arrow: () => 1,
  method: { m() {} }.m,
  builtin: Math.max,
  async: async function () {},
  generator: function* () {},
  asyncGenerator: async function* () {},
  getter: Object.getOwnPropertyDescriptor({ get a() { return 1; } }, "a")!.get,
  boundArrow: (() => 1).bind(null),
  function: function () {},
  class: class {},
  boundFunction: function () {}.bind(null),
  boundClass: (class {}).bind(null),
  map: Map,
};
const attempt = (f: () => any) => {
  try {
    return JSON.stringify(f());
  } catch (e: any) {
    return e.constructor.name;
  }
};
for (const kind in targets) {
  const p: any = new Proxy(targets[kind], trap);
  const outer: any = new Proxy(p, {});
  console.log(kind, attempt(() => new p()), attempt(() => new outer()), attempt(() => Reflect.construct(p, [])), attempt(() => Reflect.construct(function () {}, [], targets[kind])));
}
