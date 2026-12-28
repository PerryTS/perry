// `@perryts/native/c` in Node.js and Bun: what the functions of the C library
// do, on `node:fs`. Perry's native files call the C functions themselves
// (`c.ts`).
// @ts-ignore The package is written without the types of Node.js.
import * as fs from "node:fs"
import type { i32, i64, u64 } from "./numbers.ts"

// @ts-ignore The same.
const APPLE: boolean = process.platform === "darwin"

// The same numbers as in `c.ts`.
export const O_RDONLY: i32 = 0
export const O_WRONLY: i32 = 1
export const O_RDWR: i32 = 2
export const O_CREAT: i32 = APPLE ? 0x200 : 0x40
export const O_EXCL: i32 = APPLE ? 0x800 : 0x80
export const O_TRUNC: i32 = APPLE ? 0x400 : 0x200
export const O_APPEND: i32 = APPLE ? 0x8 : 0x400
export const O_CLOEXEC: i32 = APPLE ? 0x1000000 : 0x80000
export const O_DSYNC: i32 = APPLE ? 0x400000 : 0x1000
export const O_SYNC: i32 = APPLE ? 0x80 : 0x101000
export const F_FULLFSYNC: i32 = APPLE ? 51 : -1

const EBADF = 9
const EINVAL = 22
let lastError = 0

/** Why the last function that failed did. */
export function errno(): i32 {
  return lastError
}

/** The bytes of a path, without the 0 byte that ends it. */
function named(path: Uint8Array): Uint8Array {
  const end = path.indexOf(0)
  return end < 0 ? path : path.subarray(0, end)
}

/** What C returns: the result, or -1 where Node.js throws. */
function result(run: () => number): number {
  try {
    return run()
  } catch (error) {
    // Node.js and Bun give the number of the system with a minus.
    // A number that no file can have they refuse themselves.
    const { errno: number, code } = error as { errno?: unknown; code?: unknown }
    if (typeof number === "number") lastError = Math.abs(number)
    else lastError = code === "ERR_OUT_OF_RANGE" ? EBADF : EINVAL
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

/** `fsync` without the times of the file. Apple's systems have no such function. */
export function fdatasync(fd: i32): i32 {
  return result(() => (fs.fdatasyncSync(fd), 0))
}

/**
 * Only `F_FULLFSYNC`, which is what `fsync` of Node.js does on macOS. Node.js
 * has no other command.
 */
export function fcntl(fd: i32, command: i32, argument: i32): i32 {
  if (command === -1) {
    lastError = EINVAL
    return -1
  }
  if (command === F_FULLFSYNC) return fsync(fd)
  throw new Error(`fcntl(${fd}, ${command}, ${argument}) runs only in Perry's native files`)
}

export function ftruncate(fd: i32, length: i64): i32 {
  return result(() => (fs.ftruncateSync(fd, Number(length)), 0))
}

export function unlink(path: Uint8Array): i32 {
  return result(() => (fs.unlinkSync(named(path)), 0))
}

/** Gives the file `from` the name `to`, in place of a file that has it. */
export function rename(from: Uint8Array, to: Uint8Array): i32 {
  return result(() => (fs.renameSync(named(from), named(to)), 0))
}
