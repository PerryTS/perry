- **Faster parity runs.** `scripts/parity.py` compiles the cases that must run
  one at a time (port, spawn and timer modules) ahead in the parallel pool, and
  only runs them one at a time. A third of `node-suite/timers` went from 188 s
  to 43 s with the same verdicts.
