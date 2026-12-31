export class A {
  static get k(): number { return 1; }
  static set k(v: number) { console.log("set", v); }
  static k = 3;
  static plain = 1;
}
