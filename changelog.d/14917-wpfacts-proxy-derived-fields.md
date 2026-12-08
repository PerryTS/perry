Whole-program facts: a derived class's instance fields are defined on the
object `super()` returns (ECMA-262 13.3.7.1 SuperCall, 7.3.33
InitializeInstanceElements), and the facts now flow that object into the
field initializer's `this` for explicit, implicit and forwarding
constructors. A base constructor that returns a Proxy has its
`defineProperty` trap reached; with dead-body removal on, the trap was
compiled to a trap instruction and `test_gap_class_field_shape_chain` died
with SIGTRAP (#14917).
