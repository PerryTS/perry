'use strict'
class Thing {
  constructor(x) {
    if (!src || !t) throw new Error('bindings undefined for ' + x)
    this.v = src[t.C] + ':' + x
    if (!src[t.C]) throw new Error('Invalid: src[C] undefined for ' + x)
  }
}
module.exports = Thing
const { src, t } = require('./re.cjs')
