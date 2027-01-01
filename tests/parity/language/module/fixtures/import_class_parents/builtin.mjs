export class MapChild extends Map { own() { return this.size; } }
export class SetChild extends Set {}
export class ErrorChild extends Error {
  constructor(message) { super(message); this.name = "ErrorChild"; }
}
export class RangeChild extends RangeError {}
export class EventChild extends Event {}
export class TargetChild extends EventTarget {}
export class PromiseChild extends Promise {}
export class ArrayChild extends Array {}
export class BytesChild extends Uint8Array {}
export class RegExpChild extends RegExp {}
