class Task extends Function {
  field = 3;
  hello() { return "hi"; }
  get size() { return 1; }
  static make() { return new Task("return 7"); }
}
const task: any = new Task("return 7");
console.log(typeof task, task(), task.field, task.hello(), task.size);
console.log("hello" in task, Reflect.get(task, "hello") === Task.prototype.hello);
console.log(Object.getPrototypeOf(task) === Task.prototype, task instanceof Task, task instanceof Function);
console.log(Object.keys(task), task.call(null), task.bind(null)(), task.length, typeof task.apply);
const typed = Task.make();
console.log(typed.hello(), typed.size);

class Named extends Task {
  constructor() { super("a", "return a + 1"); }
  hello() { return "named " + super.hello(); }
  own() { return this.hello(); }
}
const named: any = new Named();
console.log(named.own(), named(4), named.length, named instanceof Task);

task.extra = 5;
console.log(task.extra, delete task.extra, task.extra);
