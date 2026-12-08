Whole-program facts: a Promise static called with a program constructor as
`this` (`Promise.resolve.call(C, 1)`, `Promise.all.call(Z, [])`) now reaches
that constructor and the resolve/reject functions it is handed. ECMA-262
27.2.1.5 NewPromiseCapability(C) runs `new C(executor)` for whatever
constructor `this` is; the facts modeled every such call as if `this` were
%Promise%, so with dead-body removal on the constructor body was a trap and
the program died with SIGTRAP (#15068).
