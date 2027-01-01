// `this` of a sloppy function is the global object, so `process` and `console`
// read from it are the program's, with their streams.
function self() { return this }
function out() { return this.process.stdout }
function log() { this.console.log('through this') }
const viaExpression = function () { return this.process.stderr === process.stderr }
const { process: taken } = self()

console.log(out() === process.stdout, typeof out().write)
console.log(viaExpression(), viaExpression.call(null))
console.log(self().process === process, self()['process'].stdout === process.stdout)
console.log(taken.stdout === process.stdout, self().process?.argv === process.argv)
log()

class Queue {
  process(item) { return `item ${item}` }
  run() { return this.process(1) }
}
console.log(new Queue().run())
