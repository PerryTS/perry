"use native"
import { alloc, free, type i32, type u32, u8 } from "@perryts/native"
import {
  close, creat, errno, F_FULLFSYNC, fcntl, fdatasync, fsync, ftruncate, O_APPEND, O_CLOEXEC, O_CREAT, O_DSYNC,
  O_EXCL, O_RDONLY, O_RDWR, O_SYNC, O_TRUNC, O_WRONLY, open, pread, pwrite, read, rename, unlink, write,
} from "@perryts/native/c"

function next(x: u32): u32 {
  x = (x ^ (x << 13)) >>> 0
  x = (x ^ (x >>> 17)) >>> 0
  return (x ^ (x << 5)) >>> 0
}

// Writes `blocks` blocks of bytes that follow from `seed`, reads them back
// from the last to the first and returns the sum of what it read.
export function writeAndSum(path: Uint8Array, blocks: u32, seed: u32): u32 {
  const fd = creat(path, 0o644)
  if (fd < 0) return 0
  const block = alloc(u8, 4096)
  let x = seed
  for (let b = 0; b < blocks; b++) {
    for (let i = 0; i < block.length; i++) {
      x = next(x)
      block[i] = x >>> 24
    }
    pwrite(fd, block, 4096n, BigInt(b) * 4096n)
  }
  fsync(fd)
  close(fd)
  const again = open(path, 0, 0)
  let sum = 0
  for (let b = 0; b < blocks; b++) {
    const got = pread(again, block, 4096n, BigInt(blocks - 1 - b) * 4096n)
    for (let i = 0; i < Number(got); i++) sum = (sum + block[i]) >>> 0
  }
  close(again)
  unlink(path)
  free(block)
  return sum
}

// A byte of an array before and after `pread` wrote over it.
export function readOver(path: Uint8Array): u32 {
  const fd = creat(path, 0o644)
  const bytes = alloc(u8, 4)
  bytes[0] = 200
  pwrite(fd, bytes, 4n, 0n)
  close(fd)
  const again = open(path, 0, 0)
  bytes[0] = 7
  const before = bytes[0]
  const got = pread(again, bytes, 4n, 0n)
  const after = bytes[0]
  close(again)
  unlink(path)
  free(bytes)
  return Number(got) * 1000000 + before * 1000 + after
}

// Writes and reads from where the file is, and cuts the file.
export function resize(path: Uint8Array): number {
  const fd = creat(path, 0o644)
  const bytes = alloc(u8, 8)
  for (let i = 0; i < bytes.length; i++) bytes[i] = i + 1
  let all = 0
  all += Number(write(fd, bytes, 8n))
  all += Number(write(fd, bytes, 3n)) * 10
  all += (ftruncate(fd, 5n) + 1) * 100
  close(fd)
  const again = open(path, 0, 0)
  all += Number(read(again, bytes, 2n)) * 1000
  all += Number(read(again, bytes, 8n)) * 10000
  all += Number(read(again, bytes, 8n)) * 100000
  all += Number(pread(again, bytes, 8n, 4n)) * 1000000
  all += bytes[0] * 10000000
  close(again)
  unlink(path)
  free(bytes)
  return all
}

// What fails returns -1: there is no file of this name and no file -1.
export function failures(path: Uint8Array): i32 {
  const bytes = alloc(u8, 1)
  let all = open(path, 0, 0) + unlink(path) + close(-1) + fsync(-1) + ftruncate(-1, 0n)
  all += Number(pread(-1, bytes, 1n, 0n)) + Number(pwrite(-1, bytes, 1n, 0n))
  all += Number(read(-1, bytes, 1n)) + Number(write(-1, bytes, 1n))
  free(bytes)
  return all
}

// What `errno` says after six failures: the file is there already (17), there
// is no such file (2, twice), and the file -1 is not open (9, three times).
export function reasons(path: Uint8Array, other: Uint8Array): number {
  const fd = open(path, O_RDWR | O_CREAT | O_EXCL | O_CLOEXEC, 0o644)
  if (fd < 0) return -1
  let all = 0
  if (open(path, O_WRONLY | O_CREAT | O_EXCL, 0o644) === -1) all = errno()
  if (open(other, O_RDONLY, 0) === -1) all = all * 100 + errno()
  if (rename(other, path) === -1) all = all * 100 + errno()
  if (fdatasync(-1) === -1) all = all * 10 + errno()
  if (fsync(-1) === -1) all = all * 10 + errno()
  if (close(-1) === -1) all = all * 10 + errno()
  close(fd)
  unlink(path)
  return all
}

// Writes in each way `open` knows and moves the file to another name.
export function flagsAndNames(path: Uint8Array, other: Uint8Array): number {
  const bytes = alloc(u8, 8)
  for (let i = 0; i < bytes.length; i++) bytes[i] = i + 1
  let all = 0
  const first = open(path, O_WRONLY | O_CREAT | O_TRUNC, 0o644)
  all += Number(write(first, bytes, 8n))
  close(first)
  const end = open(path, O_WRONLY | O_APPEND | O_DSYNC, 0)
  all += Number(write(end, bytes, 3n)) * 10
  close(end)
  const both = open(path, O_RDWR | O_SYNC, 0)
  all += Number(pread(both, bytes, 8n, 6n)) * 100 + bytes[2] * 1000
  all += (fdatasync(both) + 1) * 10000
  close(both)
  all += (rename(path, other) + 1) * 100000
  if (open(path, O_RDONLY, 0) === -1) all += 1000000
  const cut = open(other, O_RDWR | O_TRUNC, 0)
  all += Number(read(cut, bytes, 8n)) + 10000000
  close(cut)
  unlink(other)
  free(bytes)
  return all
}

// 1 when `F_FULLFSYNC` synced the file, 22 when this system does not know it.
export function fullSync(path: Uint8Array): i32 {
  const fd = creat(path, 0o644)
  const done = fcntl(fd, F_FULLFSYNC, 0)
  const why = done === 0 ? 1 : errno()
  close(fd)
  unlink(path)
  return why
}
