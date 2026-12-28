// Threads of Perry's native files. Here one thread does all the work.

const running = new WeakSet<Thread>()

/** A thread that `thread` started. */
export class Thread {
  // Keeps other objects from being taken for a thread.
  readonly #job: object

  constructor(job: object) {
    this.#job = job
  }
}

/**
 * Starts `run(job)` on a new thread. In a native file of Perry it runs at the
 * same time as its starter; here it has returned when `thread` returns.
 */
export function thread<T extends object>(run: (job: T) => void, job: T): Thread {
  run(job)
  const started = new Thread(job)
  running.add(started)
  return started
}

/** Waits until a thread has returned. A thread is joined once. */
export function join(thread: Thread): void {
  if (!running.delete(thread)) throw new Error("this thread was joined before")
}
