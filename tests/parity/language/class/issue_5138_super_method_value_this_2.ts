// Regression test for #5138: a `super.<method>` value stored on an instance and later invoked
// method-style ran the base method with `this=undefined`.
class Base {
  greet() { console.log('this is', this === undefined ? 'undefined' : 'defined'); }
}
class Child extends Base {
  run() { const fn = super.greet; fn(); }
}
new Child().run();
