'use strict'
exports = module.exports = {}
const src = exports.src = []
const t = exports.t = {}
let R = 0
const createToken = (name, value) => { const i = R++; t[name] = i; src[i] = value }
createToken('A', 'aaa')
createToken('B', 'bbb')
createToken('C', `${src[t.A]}-${src[t.B]}`)
