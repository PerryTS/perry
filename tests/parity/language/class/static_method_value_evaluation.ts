// A static method read as a value belongs to its own evaluation of the class:
// it reaches the private members of that evaluation's instances and refuses
// those of another one, whatever `this` it is called with.
const make = (tag: string) =>
  class M {
    #inst = tag;
    static #s = tag;
    static #read(m: any) { return m.#inst; }
    static #write(m: any, v: string) { m.#inst = v; return m.#inst; }
    static *#gen(m: any) { yield m.#inst; }
    static async #later(m: any) { return m.#inst; }
    static #has(o: any) { return #inst in o; }
    static #own() { return M.#s; }
    static read(m: any) { return m.#inst; }
    static values() {
      return { read: M.#read, write: M.#write, gen: M.#gen, later: M.#later, has: M.#has, own: M.#own };
    }
  };
const A: any = make("A");
const B: any = make("B");
const report = async (name: string, f: () => unknown): Promise<void> => {
  try {
    console.log(name, await f());
  } catch (e: any) {
    console.log(name, e.name);
  }
};
async function main(): Promise<void> {
  const cases = [["A", A, B, A.values(), A.read], ["B", B, A, B.values(), B.read]] as const;
  for (const [name, Own, Other, v, read] of cases) {
    await report(name + " read", () => v.read(new Own()));
    await report(name + " read, other", () => v.read(new Other()));
    await report(name + " read, other as this", () => v.read.call(Other, new Other()));
    await report(name + " write", () => v.write(new Own(), "new"));
    await report(name + " write, other", () => v.write(new Other(), "new"));
    await report(name + " generator", () => [...v.gen(new Own())].join());
    await report(name + " generator, other", () => [...v.gen(new Other())].join());
    await report(name + " async", () => v.later(new Own()));
    await report(name + " async, other", () => v.later(new Other()));
    await report(name + " in", () => [v.has(new Own()), v.has(new Other())].join());
    await report(name + " own static", () => v.own());
    await report(name + " public", () => read(new Own()));
    await report(name + " public, other", () => read(new Other()));
  }
}
main();
