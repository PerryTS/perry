- **wpfacts convergence pin for #15910.** A unit test now solves the 4-line
  program that reads and writes the global object under an unknown key, and
  the twelve gap cases that once ran out of compile time on that shape, each
  under an explicit work bound (1,000,000 for the repro, 20,000,000 for each
  case). A regression now fails that test by name instead of timing out a
  gap shard.
