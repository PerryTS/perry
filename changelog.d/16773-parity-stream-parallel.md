- **Stream cases run in the parallel pool.** `scripts/parity.py` no longer runs
  `node:stream` cases one at a time: they bind no port and spawn nothing, and
  their verdicts match the serial run. `node-suite/stream` went from 795 s to
  282-414 s.
