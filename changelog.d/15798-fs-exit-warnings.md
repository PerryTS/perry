Internal: deferred file writes drop a redundant unsafe block where a write's mode option is checked (on submission), and read their captures through the handle's scoped accessor at exit (#15683).
