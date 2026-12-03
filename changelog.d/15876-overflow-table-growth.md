- **Faster computed-key adds that grow an object's overflow table.** When code adds keys with `o[k] = v` past
  the first few, the table that holds them grows. The grown table now skips the per-entry write barrier when it
  is young and no incremental mark is running, and the add that fills the table grows it directly instead of
  taking the generic insert path. Eight computed keys per object take 29% fewer instructions (5.8k to 4.1k), and
  sixteen take 38% fewer (12.5k to 7.7k). A map-like workload is 29% cheaper. Objects with four or fewer
  computed keys are unchanged. The macro benchmarks are unchanged (zodwork -0.3%).
