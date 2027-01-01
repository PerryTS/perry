The moving GC tests that drain promise jobs register the scanners of the job and tick queues, so a collection between two jobs no longer leaves a stale callback in the queue of the test.
