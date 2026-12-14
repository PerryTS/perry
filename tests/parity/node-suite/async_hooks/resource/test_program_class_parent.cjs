'use strict'
// A program class named AsyncResource is an ordinary class parent: its own
// constructor and methods run, and it is the subclass's [[Prototype]].
// Only the export of node:async_hooks is Node's native AsyncResource
// (test_required_parent.cjs).
class AsyncResource {
  constructor (type) {
    this.kind = 'program:' + type
  }

  runInAsyncScope (fn, thisArg, ...args) {
    return 'program-scope:' + fn.apply(thisArg, args)
  }

  asyncId () {
    return -7
  }
}

class Handler extends AsyncResource {
  constructor () {
    super('handler')
    this.own = true
  }
}

const h = new Handler()
console.log(h.kind, h.own)
console.log(h.runInAsyncScope((a, b) => a + b, null, 2, 3))
console.log(h.asyncId())
console.log(h instanceof AsyncResource, Object.getPrototypeOf(Handler) === AsyncResource)
console.log(Object.keys(h).join(','))

