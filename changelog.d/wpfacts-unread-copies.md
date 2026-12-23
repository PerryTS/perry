**wpfacts: a run that joins a native's shared call makes no node nothing reads.**

- fix: `Array.prototype.toLocaleString` converts each element's result once on the shared call, and a throw from that conversion now reaches every run of the native, including one below a call interpreted code made (it was kept inside the program before).
- perf: a call site says which result and argument nodes it has; joining makes no node and no edge for the others. An array method makes the node holding its receiver only for a callback or a fused fill.
