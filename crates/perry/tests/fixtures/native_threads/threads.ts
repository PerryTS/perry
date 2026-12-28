"use native"
import { alloc, free, join, thread, type Thread, u8, u32 } from "@perryts/native"

function next(x: u32): u32 {
  x = (x ^ (x << 13)) >>> 0
  x = (x ^ (x >>> 17)) >>> 0
  return (x ^ (x << 5)) >>> 0
}

class Job {
  values: Uint32Array | null = null
  seed: u32 = 0
  sum: u32 = 0
  worker: Thread | null = null
}

function fill(job: Job): void {
  const values = job.values
  if (values === null) return
  let x = job.seed
  let sum: u32 = 0
  for (let round = 0; round < 20; round++) {
    for (let i = 0; i < values.length; i++) {
      x = next(x)
      values[i] = (values[i] + x) >>> 0
      sum = (sum + values[i]) >>> 0
    }
  }
  job.sum = sum
}

// Every thread has a job and an array of its own; the results are read after
// `join`.
export function own(threads: u32, length: u32, out: Uint32Array): void {
  const jobs = alloc(Job, threads)
  for (let i = 0; i < threads; i++) {
    const job = jobs[i]
    job.values = alloc(u32, length)
    job.seed = i + 1
    job.worker = thread(fill, job)
  }
  for (let i = 0; i < threads; i++) {
    const job = jobs[i]
    const worker = job.worker
    if (worker !== null) join(worker)
    const values = job.values
    if (values !== null) {
      out[i] = (job.sum ^ values[length - 1]) >>> 0
      free(values)
    }
  }
  free(jobs)
}

class Count {
  // The total, and the next index nobody has taken.
  shared: Uint32Array | null = null
  // How often each index was taken.
  taken: Uint8Array | null = null
  times: u32 = 0
  worker: Thread | null = null
}

function count(job: Count): void {
  const shared = job.shared
  const taken = job.taken
  if (shared === null || taken === null) return
  for (let i = 0; i < job.times; i++) {
    Atomics.add(shared, 0, 1)
    const index = Atomics.add(shared, 1, 1)
    Atomics.add(taken, index, 1)
  }
}

// All threads count in one array. `out` gets the total, the indexes taken and
// how many of them were taken exactly once.
export function counted(threads: u32, times: u32, out: Uint32Array): void {
  const shared = alloc(u32, 2)
  const taken = alloc(u8, threads * times)
  const jobs = alloc(Count, threads)
  for (const job of jobs) {
    job.shared = shared
    job.taken = taken
    job.times = times
    job.worker = thread(count, job)
  }
  for (const job of jobs) {
    const worker = job.worker
    if (worker !== null) join(worker)
  }
  let once = 0
  for (const n of taken) if (n === 1) once++
  out[0] = Atomics.load(shared, 0)
  out[1] = shared[1]
  out[2] = once
  free(jobs)
  free(taken)
  free(shared)
}

class Tree {
  depth: u32 = 0
  leaves: u32 = 0
}

function grow(tree: Tree): void {
  if (tree.depth === 0) {
    tree.leaves = 1
    return
  }
  const left = new Tree()
  const right = new Tree()
  left.depth = tree.depth - 1
  right.depth = tree.depth - 1
  const first = thread(grow, left)
  const second = thread(grow, right)
  join(first)
  join(second)
  tree.leaves = left.leaves + right.leaves
  free(left)
  free(right)
}

// A thread that starts threads, which start threads.
export function leaves(depth: u32): u32 {
  const tree = new Tree()
  tree.depth = depth
  join(thread(grow, tree))
  const all = tree.leaves
  free(tree)
  return all
}

class Part {
  values: Uint32Array | null = null
  from: u32 = 0
  to: u32 = 0
  worker: Thread | null = null
}

function scale(part: Part): void {
  const values = part.values
  if (values === null) return
  for (let i = part.from; i < part.to; i++) values[i] = (values[i] * 3 + i) >>> 0
}

// Threads that work on parts of the caller's array, all joined before the
// caller has it back.
export function parts(values: Uint32Array, threads: u32, each: u32): void {
  const jobs = alloc(Part, threads)
  for (let i = 0; i < threads; i++) {
    const job = jobs[i]
    job.values = values
    job.from = i * each
    job.to = (i + 1) * each
    job.worker = thread(scale, job)
  }
  for (const job of jobs) {
    const worker = job.worker
    if (worker !== null) join(worker)
  }
  free(jobs)
}
