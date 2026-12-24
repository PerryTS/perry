'use strict'
// The export of node:async_hooks, destructured from require() in a CommonJS
// module, stays Node's native AsyncResource as a class parent.
const { AsyncResource } = require('node:async_hooks')

class Native extends AsyncResource {
  constructor () {
    super('native')
    this.own = true
  }
}

const n = new Native()
console.log(n instanceof AsyncResource, n.own)
console.log(typeof n.asyncId(), n.asyncId() > 0)
console.log(n.runInAsyncScope((x) => x * 2, null, 21))
console.log(Object.getPrototypeOf(Native) === AsyncResource)
