"use native"
// Functions of the C library, for native files: each is the C function of its
// name, called directly. In Node.js and Bun `@perryts/native/c` is `c.node.ts`,
// which does the same on `node:fs`.
//
// A path is its bytes followed by a 0 byte. A length is given beside the
// array, as C wants it. A function that fails returns -1, and `errno()` then
// says why. For Linux, Android and Apple's systems.
import { fromAddress, i32, type i64, type u64 } from "@perryts/native"

declare const __platform__: number
/** macOS, iOS, tvOS, watchOS and visionOS. */
const APPLE = __platform__ === 0 || __platform__ === 1 || (__platform__ >= 6 && __platform__ <= 8)

// The flags of `open`. `O_CREAT | O_EXCL` makes a file that must be new.
export const O_RDONLY: i32 = 0
export const O_WRONLY: i32 = 1
export const O_RDWR: i32 = 2
export const O_CREAT: i32 = APPLE ? 0x200 : 0x40
export const O_EXCL: i32 = APPLE ? 0x800 : 0x80
export const O_TRUNC: i32 = APPLE ? 0x400 : 0x200
export const O_APPEND: i32 = APPLE ? 0x8 : 0x400
/** Not kept open in a program that this one starts. */
export const O_CLOEXEC: i32 = APPLE ? 0x1000000 : 0x80000
/** Each write waits for its bytes, `O_SYNC` also for what the file says of itself. */
export const O_DSYNC: i32 = APPLE ? 0x400000 : 0x1000
export const O_SYNC: i32 = APPLE ? 0x80 : 0x101000
/**
 * `fcntl(fd, F_FULLFSYNC, 0)` waits until the disk itself has the file, which
 * `fsync` does not do on Apple's systems. Elsewhere it is -1, which `fcntl`
 * refuses, and `fsync` is enough.
 */
export const F_FULLFSYNC: i32 = APPLE ? 51 : -1

// Where the C library keeps the number of the last error of a thread.
declare function __error(): u64
declare function __errno(): u64
declare function __errno_location(): u64
declare function _errno(): u64

/** Why the last function of C on this thread failed. Read it right after. */
export function errno(): i32 {
  if (APPLE) return fromAddress(i32, __error(), 1)[0]
  if (__platform__ === 2) return fromAddress(i32, __errno(), 1)[0]
  if (__platform__ === 3) return fromAddress(i32, _errno(), 1)[0]
  return fromAddress(i32, __errno_location(), 1)[0]
}

/** Opens a file; `flags` and `mode` are the numbers of the system. */
export declare function open(path: Uint8Array, flags: i32, mode: i32): i32
/** Makes a file or empties it, and opens it for writing. */
export declare function creat(path: Uint8Array, mode: i32): i32
export declare function close(fd: i32): i32
/** Reads up to `n` bytes from where the file is; returns how many. */
export declare function read(fd: i32, bytes: Uint8Array, n: u64): i64
export declare function write(fd: i32, bytes: Uint8Array, n: u64): i64
/** Reads up to `n` bytes from the byte `at`; returns how many. */
export declare function pread(fd: i32, bytes: Uint8Array, n: u64, at: i64): i64
export declare function pwrite(fd: i32, bytes: Uint8Array, n: u64, at: i64): i64
export declare function fsync(fd: i32): i32
/** `fsync` without the times of the file. Apple's systems have no such function. */
export declare function fdatasync(fd: i32): i32
/** Does what `command` says, a number of the system. */
export declare function fcntl(fd: i32, command: i32, argument: i32): i32
export declare function ftruncate(fd: i32, length: i64): i32
export declare function unlink(path: Uint8Array): i32
/** Gives the file `from` the name `to`, in place of a file that has it. */
export declare function rename(from: Uint8Array, to: Uint8Array): i32
