'use strict'
const Thing = require('./cons.cjs')
const minimum = [new Thing('top-level')]
module.exports = function () { return minimum[0].v }
