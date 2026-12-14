- **Whole-program facts: four reachability gaps under dead-body removal.**
  - a derived class's instance fields are defined on the object `super()`
    returns (ECMA-262 13.3.7.1 SuperCall, 7.3.33 InitializeInstanceElements),
    and the facts now flow that object into the field initializer's `this` for
    explicit, implicit and forwarding constructors. A base constructor that
    returns a Proxy has its `defineProperty` trap reached; with dead-body
    removal on, the trap was compiled to a trap instruction and
    `test_gap_class_field_shape_chain` died with SIGTRAP (#14917).
  - an iterator helper (`map`, `filter`, `toArray`, `forEach`, ...) on
    `%IteratorPrototype%` now reaches the receiver's `next` and the helper's
    callback when the receiver is a program object, whether the helper is
    called explicitly (`Iterator.prototype.toArray.call(plainIterator)`,
    `P.map.call(it, cb)`, #14918) or inherited by a program iterator (`class
    MyIt extends Iterator`, an `Object.create(%IteratorPrototype%)` object
    with its own `next`, #15069). The global `Iterator` is a modeled namespace
    whose `prototype` is `%IteratorPrototype%`, and a helper on a non-builtin
    receiver runs GetIteratorDirect (ECMA-262 27.1.4): it reads and calls the
    receiver's `next` and feeds the values to the helper; `take` and `drop`
    convert their limit with ToNumber, so its `valueOf` runs. With dead-body
    removal on, those bodies were compiled to a trap and the program died with
    SIGTRAP.
  - a Promise static called with a program constructor as `this`
    (`Promise.resolve.call(C, 1)`, `Promise.all.call(Z, [])`) now reaches that
    constructor and the resolve/reject functions it is handed, the reject
    function receiving the rejection reason. ECMA-262
    27.2.1.5 NewPromiseCapability(C) runs `new C(executor)` for whatever
    constructor `this` is; the facts modeled every such call as if `this` were
    %Promise%, so with dead-body removal on the constructor body was a trap
    and the program died with SIGTRAP (#15068).
  - `super(iterable)` into `Map`, `WeakMap`, `Set` or `WeakSet` now reaches
    the subclass's `set` / `add` override, for every subclass one `new` site
    builds. The collection constructors call
    the adder looked up on the new instance once per entry (ECMA-262 24.1.1.2
    AddEntriesFromIterable, 24.2.1.1); the facts ran the native constructor
    without that call, so with dead-body removal on an overriding `set` was a
    trap and the program died with SIGTRAP (#15072).
