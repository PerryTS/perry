"use native"
import { alloc, free, join, thread, type Thread, type u32 } from "@perryts/native"

class Job {
  from: u32 = 0
  to: u32 = 0
  sum: u32 = 0
  shared: Uint32Array | null = null
  worker: Thread | null = null
}

function add(job: Job): void {
  const shared = job.shared
  for (let i = job.from; i < job.to; i++) {
    job.sum += i
    if (shared !== null) Atomics.add(shared, 0, i)
  }
}

// The numbers below `threads * each`, added on threads that each take a part.
// `shared[0]` gets the sum from all of them at once, `shared[1]` the sum of
// what each thread added for itself.
export function sumOnThreads(threads: u32, each: u32, shared: Uint32Array): u32 {
  const jobs = alloc(Job, threads)
  for (let i = 0; i < threads; i++) {
    const job = jobs[i]
    job.from = i * each
    job.to = (i + 1) * each
    job.shared = shared
    job.worker = thread(add, job)
  }
  let joined: u32 = 0
  for (const job of jobs) {
    const worker = job.worker
    if (worker !== null) {
      join(worker)
      joined++
    }
    shared[1] += job.sum
  }
  free(jobs)
  return joined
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
export function leavesOnThreads(depth: u32): u32 {
  const tree = new Tree()
  tree.depth = depth
  join(thread(grow, tree))
  const leaves = tree.leaves
  free(tree)
  return leaves
}
