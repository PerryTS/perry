Whole-program facts: a nested function value is a new object for every run
of the body that evaluates it, with or without captures (ECMA-262 10.2.3
OrdinaryFunctionCreate). A run's `F.prototype = P` and statics written on
its `F` are no longer seen through another run's `F`, and `new F()` takes
its prototype from its own run's `F`. The code stays one: every run's object
calls the same body. `PERRY_FACTS_FNBIRTH=0` turns the rule off.
