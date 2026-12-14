`PERRY_VERIFY_FACTS=1` now also checks dead sites: every read or call site the
whole-program facts judge dead (no value ever reaches its receiver, so it never
runs; this includes every site inside a region R-DEAD-REGION declares never
run) reports `PERRY_FALSE_PROOF` with verdict `Dead` and exits 86 when it is
reached. Before, only known-inactive function bodies trapped. The dead sites
reach codegen per module in `ElisionFacts::dead_sites`, keyed like the other
per-site facts by source offset and key. Normal builds are unchanged.
