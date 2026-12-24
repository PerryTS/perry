// Regression test for #4908: subclassing a native member base whose trailing property name equals
// the subclass's OWN name — the canonical node:http shape `class Agent extends http.Agent { ... }`
// — OOM-crashed codegen.
// The minimal trigger with no method, no super, no captured let: an *empty* `class Agent extends
// http.Agent {}` was already enough to OOM-crash codegen (the self-referential parent edge, not the
// method body, is the loop). Guards against a narrower fix that only handles the method-bearing ...
const http = require('http');
class Agent extends http.Agent {}
console.log('ok', typeof new Agent() === 'object');
