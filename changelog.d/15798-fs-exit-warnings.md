Internal: the exit path of deferred file writes drops a redundant unsafe block and reads its captures through the handle's scoped accessor (#15683).
