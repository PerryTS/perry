"use native"
import { alloc, free, join, thread, type Thread, type u32 } from "@perryts/native"

class Job {
  values: Uint32Array | null = null
  counter: Uint32Array | null = null
  from: u32 = 0
  to: u32 = 0
  sum: u32 = 0
  worker: Thread | null = null
}

function work(job: Job): void {
  const values = job.values
  const counter = job.counter
  if (values === null || counter === null) return
  let sum: u32 = 0
  for (let i = job.from; i < job.to; i++) {
    sum = (sum * 31 + values[i]) >>> 0
    Atomics.add(counter, 0, 1)
  }
  job.sum = sum
}

// Sums `values` on 8 threads, each with a part of its own, and adds one to
// `counter[0]` for every value.
export function sumOn8(values: Uint32Array, counter: Uint32Array): u32 {
  const each = values.length >>> 3
  const jobs = alloc(Job, 8)
  for (let i = 0; i < 8; i++) {
    const job = jobs[i]
    job.values = values
    job.counter = counter
    job.from = i * each
    job.to = (i + 1) * each
    job.worker = thread(work, job)
  }
  let sum: u32 = 0
  for (const job of jobs) {
    const worker = job.worker
    if (worker !== null) join(worker)
    sum = (sum ^ job.sum) >>> 0
  }
  free(jobs)
  return sum
}
