"use native"
import { alloc, free, type i32, type u32, u8 } from "@perryts/native"
import { close, creat, fsync, ftruncate, open, pread, pwrite, read, unlink, write } from "@perryts/native/c"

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
