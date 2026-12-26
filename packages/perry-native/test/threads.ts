// `thread` and `join`. In a native file compiled by Perry the threads are real;
// in Node, Bun and Perry's regular files one thread does all the work.
import { alloc, join, thread, u32, type Thread } from "@perryts/native"
import { equal, throws } from "./check.ts"
import { leavesOnThreads, sumOnThreads } from "./programs/workers.ts"

class Job {
  from: u32 = 0
  to: u32 = 0
  sum: u32 = 0
  shared: Uint32Array | null = null
  worker: Thread | null = null
}

function add(job: Job): void {
  for (let i = job.from; i < job.to; i++) {
    job.sum += i
    if (job.shared !== null) Atomics.add(job.shared, 0, i)
  }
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
}

export function testThreads(): void {
  const shared = alloc(u32, 1)
  const jobs = alloc(Job, 4)
  for (let i = 0; i < jobs.length; i++) {
    const job = jobs[i]
    job.from = i * 100
    job.to = (i + 1) * 100
    job.shared = shared
    job.worker = thread(add, job)
  }
  let joined = 0
  let total = 0
  for (const job of jobs) {
    if (job.worker !== null) {
      join(job.worker)
      joined++
    }
    total += job.sum
  }
  equal("threads: all were joined", joined, 4)
  equal("threads: each job has its own sum", jobs[3].sum, 34950)
  equal("threads: the sums together", total, 79800)
  equal("threads: the shared sum", Atomics.load(shared, 0), 79800)

  const tree = new Tree()
  tree.depth = 5
  const root = thread(grow, tree)
  join(root)
  equal("threads: a thread starts threads", tree.leaves, 32)

  const sums = new Uint32Array(2)
  equal("threads: a native file joins all", sumOnThreads(8, 1000, sums), 8)
  equal("threads: a native file adds in one place", sums[0], 31996000)
  equal("threads: a native file adds in each job", sums[1], 31996000)
  equal("threads: a native thread starts threads", leavesOnThreads(6), 64)

  throws("threads: joined twice", Error, () => {
    const job = new Job()
    const worker = thread(add, job)
    join(worker)
    join(worker)
  })
}
