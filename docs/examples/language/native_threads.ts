"use native"
import { alloc, free, join, thread, type Thread, u32 } from "@perryts/native"

class Job {
  counter: Uint32Array | null = null
  times: u32 = 0
  worker: Thread | null = null
}

function count(job: Job): void {
  const counter = job.counter
  if (counter === null) return
  for (let i = 0; i < job.times; i++) Atomics.add(counter, 0, 1)
}

export function countOn(threads: u32, times: u32): u32 {
  const counter = alloc(u32, 1)
  const jobs = alloc(Job, threads)
  for (const job of jobs) {
    job.counter = counter
    job.times = times
    job.worker = thread(count, job)
  }
  for (const job of jobs) {
    if (job.worker !== null) join(job.worker)
  }
  const total = counter[0]
  free(jobs)
  free(counter)
  return total
}
