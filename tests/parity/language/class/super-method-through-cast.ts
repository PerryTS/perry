// A cast, `!` or parentheses around `super.method` leave the call's `this`.
class Base {
  value = "base";
  who(...rest: any[]) {
    return `${this === undefined ? "no this" : this.value} ${rest.length}`;
  }
}
class Child extends Base {
  value = "child";
  who(...rest: any[]) {
    return `own ${rest.length}`;
  }
  all() {
    const args = [1, 2];
    return [
      (super.who as any)(1),
      (super.who)(1),
      super.who!(1),
      (super["who"] as any)(1),
      (super.who as any)(...args),
      (() => (super.who as any)(1))(),
    ];
  }
}
for (const line of new Child().all()) console.log(line);
