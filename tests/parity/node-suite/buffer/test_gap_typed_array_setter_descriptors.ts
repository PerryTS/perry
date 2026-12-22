const view: any = new Int16Array(3);
const other: any = {};
let calls = "";
Object.defineProperty(Int16Array.prototype, "mark", {
  configurable: true,
  get() { return 7; },
  set(this: any, value: number) {
    calls += (this === view ? "v" : this === other ? "o" : "?") + value;
  }
});
view.mark = 1;
view["mark"] += 2;
console.log(Reflect.set(view, "mark", 3), Reflect.set(view, "mark", 4, other));
console.log(calls, Object.hasOwn(view, "mark"), Object.hasOwn(other, "mark"));
Object.defineProperty(Int16Array.prototype, "blocked", { value: 8, writable: false });
Object.defineProperty(Int16Array.prototype, "readable", { get() { return 6; } });
console.log(Reflect.set(view, "blocked", 1), Reflect.set(view, "readable", 2));
Object.defineProperty(view, "mark", { value: 0, writable: true });
view.mark = 5;
console.log(calls, view.mark);
