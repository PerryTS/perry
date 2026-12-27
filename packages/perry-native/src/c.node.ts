// `@perryts/native/c` in Node.js and Bun: what the functions of the C library
// do, on `node:fs`. Perry's native files call the C functions themselves
// (`c.ts`).
// @ts-ignore The package is written without the types of Node.js.
import * as fs from "node:fs"
import type { i32, i64, u64 } from "./numbers.ts"

/** The bytes of a path, without the 0 byte that ends it. */
function named(path: Uint8Array): Uint8Array {
  const end = path.indexOf(0)
  return end < 0 ? path : path.subarray(0, end)
}

/** What C returns: the result, or -1 where Node.js throws. */
function result(run: () => number): number {
  try {
    return run()
  } catch {
    return -1
  }
}

/** Opens a file; `flags` and `mode` are the numbers of the system. */
export function open(path: Uint8Array, flags: i32, mode: i32): i32 {
  return result(() => fs.openSync(named(path), flags, mode))
}

/** Makes a file or empties it, and opens it for writing. */
export function creat(path: Uint8Array, mode: i32): i32 {
  return result(() => fs.openSync(named(path), "w", mode))
}

export function close(fd: i32): i32 {
  return result(() => (fs.closeSync(fd), 0))
}

/** Reads up to `n` bytes from where the file is; returns how many. */
export function read(fd: i32, bytes: Uint8Array, n: u64): i64 {
  return BigInt(result(() => fs.readSync(fd, bytes, 0, Number(n), null)))
}

export function write(fd: i32, bytes: Uint8Array, n: u64): i64 {
  return BigInt(result(() => fs.writeSync(fd, bytes, 0, Number(n), null)))
}

/** Reads up to `n` bytes from the byte `at`; returns how many. */
export function pread(fd: i32, bytes: Uint8Array, n: u64, at: i64): i64 {
  return BigInt(result(() => fs.readSync(fd, bytes, 0, Number(n), at)))
}

export function pwrite(fd: i32, bytes: Uint8Array, n: u64, at: i64): i64 {
  return BigInt(result(() => fs.writeSync(fd, bytes, 0, Number(n), Number(at))))
}

export function fsync(fd: i32): i32 {
  return result(() => (fs.fsyncSync(fd), 0))
}

export function ftruncate(fd: i32, length: i64): i32 {
  return result(() => (fs.ftruncateSync(fd, Number(length)), 0))
}

export function unlink(path: Uint8Array): i32 {
  return result(() => (fs.unlinkSync(named(path)), 0))
}
