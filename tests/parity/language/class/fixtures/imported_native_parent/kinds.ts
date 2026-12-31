import { AsyncResource } from "node:async_hooks";
import { EventEmitter } from "node:events";
import { Agent } from "node:http";
import { Socket } from "node:net";
import { Duplex, PassThrough, Readable, Transform, Writable } from "node:stream";
import * as stream from "node:stream";
import { Gzip } from "node:zlib";

export class OfReadable extends Readable { f = "f"; b: string; constructor(t: string) { super(); this.b = t; } }
export class OfMember extends stream.Readable { f = "f"; b: string; constructor(t: string) { super(); this.b = t; } }
export class OfWritable extends Writable { f = "f"; b: string; constructor(t: string) { super(); this.b = t; } }
export class OfDuplex extends Duplex { f = "f"; b: string; constructor(t: string) { super(); this.b = t; } }
export class OfTransform extends Transform { f = "f"; b: string; constructor(t: string) { super(); this.b = t; } }
export class OfPassThrough extends PassThrough { f = "f"; b: string; constructor(t: string) { super(); this.b = t; } }
export class OfEmitter extends EventEmitter { f = "f"; b: string; constructor(t: string) { super(); this.b = t; } }
export class OfAgent extends Agent { f = "f"; b: string; constructor(t: string) { super(); this.b = t; } }
export class OfSocket extends Socket { f = "f"; b: string; constructor(t: string) { super(); this.b = t; } }
export class OfAsyncResource extends AsyncResource { f = "f"; b: string; constructor(t: string) { super(t); this.b = t; } }
export class OfGzip extends (Gzip as any) { f = "f"; b: string; constructor(t: string) { super(); this.b = t; } }
export class OfMap extends Map<string, string> { f = "f"; b: string; constructor(t: string) { super(); this.b = t; } }
export class OfArray extends Array<string> { f = "f"; b: string; constructor(t: string) { super(); this.b = t; } }
export class OfError extends Error { f = "f"; b: string; constructor(t: string) { super(t); this.b = t; } }
export class OfBytes extends Uint8Array { f = "f"; b: string; constructor(t: string) { super(1); this.b = t; } }
export class OfURL extends URL { f = "f"; b: string; constructor(t: string) { super("http://h/" + t); this.b = t; } }
export class OfWebStream extends ReadableStream<string> { f = "f"; b: string; constructor(t: string) { super(); this.b = t; } }
