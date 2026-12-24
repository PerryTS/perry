// Classes language/function/proven-member-call.ts calls through receivers it cannot name.
export class Base {
  who(a: any): any { return "base" + a; }
  many(...r: any[]): any { return ["base", r]; }
  args(this: any): any { return arguments.length; }
}
export class Far extends Base { who(a: any) { return "far" + a; } }
class Hidden extends Base { many(a: any, b: any) { return ["hidden", a, b]; } }
export function pick(i: number): any { return i === 0 ? new Hidden() : new Far(); }
