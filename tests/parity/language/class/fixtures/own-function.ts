export class Function {
  name: string;
  constructor(name: string) { this.name = name; }
  hello() { return "hello " + this.name; }
  get size() { return this.name.length; }
  static make() { return "made"; }
}
