export class Stack {
  parent: Stack | null;
  id: number;
  constructor(parent: Stack | null, id: number) {
    this.parent = parent;
    this.id = id;
  }
  push(id: number): Stack {
    return new Stack(this, id);
  }
  pop(): Stack | null {
    return this.parent;
  }
  shift(): string {
    return "shift of " + this.id;
  }
  unshift(v: unknown): string {
    return "unshift " + v + " on " + this.id;
  }
  indexOf(v: unknown): string {
    return "indexOf " + v + " in " + this.id;
  }
  join(sep: string): string {
    let out = "";
    for (let n: Stack | null = this; n; n = n.parent) out = out ? n.id + sep + out : "" + n.id;
    return out;
  }
  forEach(f: (id: number) => void): string {
    for (let n: Stack | null = this; n; n = n.parent) f(n.id);
    return "visited";
  }
  reverse(): string {
    return "reverse of " + this.id;
  }
}

export class LoudStack extends Stack {
  pop(): Stack | null {
    console.log("loud pop", this.id);
    return super.pop();
  }
}

/** Calls `pop` on an instance whose constructor has not finished. */
export class EarlyStack extends Stack {
  seen: string;
  constructor(observe: (s: Stack) => string) {
    super(null, 7);
    this.seen = observe(this);
    this.parent = new Stack(null, 8);
  }
}

export type Rows = number[];
