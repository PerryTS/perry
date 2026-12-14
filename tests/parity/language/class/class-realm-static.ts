// CLASSREALM: a class value's first use (a static call) births the Function
// family alone; statics, static fields and static inheritance still behave.
class Counter {
  static count = 0;
  static bump(n: number): number {
    Counter.count += n;
    return Counter.count;
  }
  static get twice(): number {
    return Counter.count * 2;
  }
}
console.log("bump", Counter.bump(3), Counter.bump(4));
console.log("twice", Counter.twice);
class Sub extends Counter {
  static bump(n: number): number {
    return super.bump(n * 10);
  }
}
console.log("sub", Sub.bump(1), Counter.count, Sub.count);
console.log("names", Counter.name, Sub.name, Counter.length);
console.log("own", Object.getOwnPropertyNames(Counter).sort().join());
console.log("sub proto", Object.getPrototypeOf(Sub) === Counter);
console.log("typeof", typeof Counter.bump, typeof (Counter as any).call);
