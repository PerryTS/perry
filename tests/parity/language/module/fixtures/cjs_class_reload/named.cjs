const step = 2;
class Counter {
  static made = 0;
  constructor() { Counter.made += step; }
}
module.exports.Counter = Counter;
module.exports.make = () => new Counter();
