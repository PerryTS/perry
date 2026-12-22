Reading the facts off a solved program no longer costs more than solving it.
A node with thousands of arithmetic uses was scanned once per use, each step
built its own table of instance copies, and several steps searched whole
program lists per site. `PERRY_FACTS_REPORT=1` now names the wall time of
each step. No fact changes.
