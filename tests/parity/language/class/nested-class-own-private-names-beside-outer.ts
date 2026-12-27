// A nested class method that also reads an outer private name keeps its own class's private names to its own evaluation.
const T = (f: () => any) => { try { return String(f()); } catch (e: any) { return e.constructor.name; } };
function make(k: string) {
  return class Outer {
    #x = k;
    node() {
      class Node {
        #v = "v" + k;
        #w() { return "w" + k; }
        get acc(): any { return T(() => (this as any).outer.#x) + this.#v; }
        both(o: any) { return o.#x + this.#v; }
        flipped(o: any) { return this.#v + o.#x; }
        has(o: any) { return (#x in o) + "," + (#v in this); }
        method(o: any) { return o.#x + this.#w(); }
        write(o: any) { o.#x = o.#x + "!"; this.#v = "new"; return this.#v; }
        arrow(o: any) { return [1].map(() => o.#x + this.#v).join(); }
        inner(o: any) { return (() => (() => o.#x + this.#v)())(); }
        other(o: any, p: any) { return o.#x + T(() => p.#v) + T(() => p.both(o)) + T(() => this.#v); }
        own(o: any) { return o.#x + T(() => (this as any).both(o)) + T(() => this.#v); }
        deep(o: any) {
          class Leaf { #y = "y" + k; all(p: any, n: any) { return [T(() => p.#x), T(() => n.#v), T(() => this.#y)].join(); } }
          return [new Leaf(), Leaf.prototype.all] as any;
        }
      }
      const node: any = new Node();
      node.outer = this;
      return node;
    }
  };
}
const outers: any[] = ["a", "b", "c"].map((k) => new (make(k))());
const nodes = outers.map((o) => o.node());
const names = ["both", "flipped", "has", "method", "arrow", "inner", "other", "own", "write", "both"];
for (let i = 0; i < 3; i++) for (let j = 0; j < 3; j++) for (const outer of [outers[i], outers[j]]) {
  const get = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(nodes[i]), "acc")!.get!;
  console.log(i, j, names.map((n) => T(() => nodes[i][n].call(nodes[j], outer, nodes[i]))).join(" | "), T(() => get.call(nodes[j])));
}
const leaves = nodes.map((n, i) => n.deep(outers[i]));
for (let i = 0; i < 3; i++) for (let j = 0; j < 3; j++) console.log(i, j, leaves[i][1].call(leaves[j][0], outers[i], nodes[i]), leaves[i][1].call(leaves[j][0], outers[j], nodes[j]));
