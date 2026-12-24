// Regression test for #5138: a `super.<method>` value stored on an instance and later invoked
// method-style ran the base method with `this=undefined`.
class Base {
  _complete() { console.log('base complete', this.tag); }
}
class Child extends Base {
  tag = 'child';
  _complete: () => void;
  constructor(onComplete?: () => void) {
    super();
    this._complete = onComplete ? onComplete : super._complete;
  }
}
const c = new Child();
c._complete();
