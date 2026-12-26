"use native"
// Functions of the C library, for native files: each is the C function of its
// name, called directly. In Node.js and Bun `@perryts/native/c` is `c.node.ts`,
// which does the same on `node:fs`.
//
// A path is its bytes followed by a 0 byte. A length is given beside the
// array, as C wants it. A function that fails returns -1.
import type { i32, i64, u64 } from "@perryts/native"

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
export declare function ftruncate(fd: i32, length: i64): i32
export declare function unlink(path: Uint8Array): i32
