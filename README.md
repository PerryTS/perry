# Perry benchmarks

2026-12-30 07:16 UTC, commit `0fc8c53159`, perry-dev build, Apple M5 Pro, 18 cores, Darwin 27.0.0, Node 26.12.1. 95 cases, median of 3 runs.

A development build on one Mac: the times are not those of a release.

## Slower since the last run

| Case | What | Before | Now | Change |
| --- | ---: | ---: | ---: | ---: |
| apps/batch | size | 10.3 MB | 10.7 MB | +3.4 % |
| apps/buffer_transcode | size | 10.0 MB | 10.3 MB | +3.5 % |
| apps/date_format_parse | size | 9.8 MB | 10.2 MB | +3.7 % |
| apps/json_parse_1mb | size | 10.2 MB | 10.6 MB | +3.4 % |
| apps/json_stringify_1mb | size | 10.1 MB | 10.4 MB | +3.6 % |
| apps/map_1m | size | 9.8 MB | 10.2 MB | +3.7 % |
| apps/object_deep_clone | size | 9.8 MB | 10.1 MB | +3.6 % |
| apps/promise_all_chains | size | 10.3 MB | 10.7 MB | +3.4 % |
| apps/regex_replace | size | 10.1 MB | 10.4 MB | +3.6 % |
| apps/string_concat_csv | size | 9.8 MB | 10.1 MB | +3.4 % |
| apps/string_split_map_join | size | 9.8 MB | 10.2 MB | +3.5 % |
| apps/string_template_interp | size | 9.8 MB | 10.1 MB | +3.4 % |
| arrays/buffer-bytes | size | 10.0 MB | 10.3 MB | +3.3 % |
| arrays/buffer-numbers | size | 10.0 MB | 10.4 MB | +3.6 % |
| arrays/buffer-text | size | 10.1 MB | 10.4 MB | +3.6 % |
| arrays/data-view | size | 10.0 MB | 10.4 MB | +3.6 % |
| arrays/grow | size | 9.8 MB | 10.2 MB | +3.7 % |
| arrays/map-number-keys | size | 9.8 MB | 10.2 MB | +3.7 % |
| arrays/map-string-keys | size | 9.8 MB | 10.2 MB | +3.7 % |
| arrays/matrix-multiply | size | 10.3 MB | 10.7 MB | +3.4 % |
| arrays/methods | size | 9.8 MB | 10.2 MB | +3.7 % |
| arrays/nested-loops | size | 10.3 MB | 10.7 MB | +3.2 % |
| arrays/numeric-downgrade | size | 9.9 MB | 10.2 MB | +3.5 % |
| arrays/numeric-elements | size | 9.8 MB | 10.2 MB | +3.5 % |
| arrays/prime-sieve | size | 9.8 MB | 10.2 MB | +3.5 % |
| arrays/queue-shift | size | 9.8 MB | 10.2 MB | +3.5 % |
| arrays/read | size | 10.3 MB | 10.7 MB | +3.2 % |
| arrays/set-dedupe | size | 9.8 MB | 10.2 MB | +3.5 % |
| arrays/sort-numbers | size | 9.8 MB | 10.2 MB | +3.5 % |
| arrays/sort-objects | size | 9.8 MB | 10.2 MB | +3.7 % |
| arrays/splice | size | 9.8 MB | 10.2 MB | +3.5 % |
| arrays/typed-array-untyped | size | 10.4 MB | 10.8 MB | +3.3 % |
| arrays/write | size | 10.3 MB | 10.7 MB | +3.2 % |
| async/await | size | 10.3 MB | 10.7 MB | +3.4 % |
| async/file-copy | size | 10.2 MB | 10.5 MB | +3.4 % |
| async/file-transform | size | 11.0 MB | 11.3 MB | +3.0 % |
| async/generator | size | 10.3 MB | 10.7 MB | +3.4 % |
| async/promise-all | size | 10.3 MB | 10.7 MB | +3.5 % |
| async/set-immediate | size | 9.8 MB | 10.2 MB | +3.5 % |
| classes/accessors | size | 9.8 MB | 10.2 MB | +3.5 % |
| classes/create | size | 9.8 MB | 10.2 MB | +3.7 % |
| classes/dictionary | size | 9.9 MB | 10.2 MB | +3.5 % |
| classes/inheritance | size | 9.9 MB | 10.2 MB | +3.7 % |
| classes/method-calls | size | 9.8 MB | 10.2 MB | +3.7 % |
| classes/object-spread | size | 9.8 MB | 10.2 MB | +3.7 % |
| classes/private | size | 10.2 MB | 10.5 MB | +3.4 % |
| classes/property-access | size | 10.4 MB | 10.8 MB | +3.2 % |
| gc/binary-trees | size | 9.8 MB | 10.2 MB | +3.7 % |
| gc/short-lived | size | 9.8 MB | 10.2 MB | +3.5 % |
| gc/survivors | size | 10.1 MB | 10.5 MB | +3.6 % |
| http/hello | size | 20.7 MB | 20.9 MB | +1.1 % |
| http/http2 | size | 20.7 MB | 21.0 MB | +1.2 % |
| http/json | size | 20.7 MB | 21.0 MB | +1.2 % |
| json/readonly-indexed | size | 10.4 MB | 10.8 MB | +3.3 % |
| json/readonly | size | 10.3 MB | 10.6 MB | +3.2 % |
| json/roundtrip | size | 10.3 MB | 10.6 MB | +3.2 % |
| json/typed-roundtrip | size | 10.3 MB | 10.6 MB | +3.2 % |
| language/closure-call | size | 9.8 MB | 10.2 MB | +3.7 % |
| language/date-format | size | 9.9 MB | 10.2 MB | +3.5 % |
| language/event-emitter | size | 11.4 MB | 11.5 MB | +1.1 % |
| language/fibonacci | size | 9.8 MB | 10.2 MB | +3.5 % |
| language/generator | size | 9.8 MB | 10.2 MB | +3.4 % |
| language/harmonic-sum | size | 9.8 MB | 10.2 MB | +3.7 % |
| language/int-arithmetic | size | 10.0 MB | 10.3 MB | +3.3 % |
| language/loop-data-dependent | size | 9.8 MB | 10.2 MB | +3.5 % |
| language/mandelbrot | size | 9.8 MB | 10.2 MB | +3.7 % |
| language/modulo-loop | size | 9.8 MB | 10.2 MB | +3.7 % |
| language/modulo-sum | size | 9.8 MB | 10.2 MB | +3.7 % |
| language/throw-catch | size | 9.8 MB | 10.2 MB | +3.5 % |
| packages/date-fns | size | 11.1 MB | 11.4 MB | +3.3 % |
| packages/dayjs | size | 22.3 MB | 22.6 MB | +1.4 % |
| packages/jsonwebtoken | size | 29.0 MB | 29.3 MB | +1.3 % |
| packages/lru-cache | size | 18.8 MB | 19.1 MB | +1.4 % |
| packages/qs | size | 28.9 MB | 29.3 MB | +1.3 % |
| packages/validator | size | 22.8 MB | 23.1 MB | +1.3 % |
| packages/zod | size | 28.3 MB | 28.7 MB | +1.3 % |
| size/async | size | 10.3 MB | 10.6 MB | +3.4 % |
| size/cli | size | 10.2 MB | 10.5 MB | +3.4 % |
| size/json | size | 10.2 MB | 10.5 MB | +3.4 % |
| size/loop | size | 9.7 MB | 10.1 MB | +3.6 % |
| strings/concat | size | 9.8 MB | 10.2 MB | +3.5 % |
| strings/heavy | size | 9.8 MB | 10.2 MB | +3.7 % |
| strings/regexp-exec | size | 10.2 MB | 10.6 MB | +3.6 % |
| strings/regexp-replace | size | 10.1 MB | 10.5 MB | +3.6 % |
| strings/split-join | size | 9.8 MB | 10.2 MB | +3.4 % |
| strings/template | size | 9.8 MB | 10.2 MB | +3.5 % |
| strings/unicode-scan | instructions | 899 M | 947 M | +5.4 % |
| strings/unicode-scan | size | 9.8 MB | 10.2 MB | +3.5 % |

Commits between `1024f9e543` and `0fc8c53159` that touch the code of Perry:

- 0fc8c53159 chore: mend the warnings of the command line (#18938)
- 6963305a95 perf(facts): objects of one template stay apart by their maker in a large analysis
- 98a85462ae fix: perry-stdlib compiles with the TLS features alone (#18935)
- 1ae2842e76 fix(util): inspect sorts entries as printed, takes depth -1 and names stream classes (#18895)
- a41e6b93df chore: mend the warnings of the lowering and the transforms (#18933)
- ff509093b4 perf(string): search for a short text without a heap copy of it
- 79e648a2ef perf(url): find a URLSearchParams entry without copying the list
- b45cf0ecdf fix(util): inspect reads maxArrayLength and breakLength (#18889)
- b6a08f08ae fix(util): isDeepStrictEqual reads skipPrototype, and inspect a toStringTag getter (#18890)
- ecfd9e617c fix: perry.permissions also covers program texts that reach eval or Function through a value (#18929)
- 57f6f2fe9f chore: mend the warnings of the stdlib (#18928)
- 0235449d9d perf(http): make the headers of a request with known names in one step
- c20342d1e9 fix(http): a handler that cancels an upload's web stream can still answer (#18892)
- 9b52abb000 fix(intl): dates with only some fields take the locale's CLDR pattern (#18474) (#18894)
- b3a05e1789 fix(util): an inspect option that was not written is absent (#18891)
- 0496875848 fix(assert): spread calls through assert/strict, and an explicit undefined message (#18888)
- 11f3df0836 chore: mend the warnings of the UI crates (#18924)
- 108498ddbe fix(facts): [[GetPrototypeOf]] of a value is one rule
- cf8b5b6d3a fix(verify-facts): the length check of an indexed owner reads the bag, not the link
- 4a93ccce19 test(facts): two cost and control tests run in the production order
- 4b00d3c99a fix(facts): the prototype of a native error instance is that error's prototype
- 4bd72f4ff3 fix(facts): a namespace has no key for a declaration exported under another name
- 70baf10d39 fix(facts): a call of a static field runs with the class as this
- c6f684e9e6 fix(facts): the descriptor map of a class holds its prototype object
- 65a6f73628 fix(facts): Reflect.defineProperty gives a Boolean, not its target
- and 122 more: `git log --oneline 1024f9e543..0fc8c53159 -- crates`

## Faster since the last run

| Case | What | Before | Now | Change |
| --- | ---: | ---: | ---: | ---: |
| apps/object_deep_clone | instructions | 153 M | 148 M | -3.5 % |
| arrays/numeric-elements | instructions | 1,022 M | 321 M | -68.6 % |
| arrays/sort-numbers | instructions | 2,061 M | 293 M | -85.8 % |
| arrays/sort-numbers | memory | 38.3 MB | 13.3 MB | -65.4 % |
| async/file-copy | instructions | 3,169 M | 3,065 M | -3.3 % |
| classes/dictionary | instructions | 4,945 M | 3,268 M | -33.9 % |
| classes/property-access | instructions | 661 M | 124 M | -81.3 % |
| http/fetch | instructions | 1,189 M | 1,153 M | -3.0 % |
| http/json | instructions | 5,006 M | 4,662 M | -6.9 % |
| language/sha256 | compile memory | 1,268.1 MB | 976.0 MB | -23.0 % |
| packages/commander | instructions | 1,244 M | 1,194 M | -4.1 % |
| packages/commander | compile memory | 1,749.2 MB | 1,477.1 MB | -15.6 % |
| packages/fastify | instructions | 2,866 M | 2,729 M | -4.8 % |
| packages/fastify | compile memory | 3,738.6 MB | 2,544.3 MB | -31.9 % |
| packages/lru-cache | compile instructions | 57.1 G | 52.4 G | -8.2 % |
| packages/qs | instructions | 2,567 M | 2,291 M | -10.8 % |
| packages/uuid | instructions | 310 M | 175 M | -43.6 % |
| packages/validator | compile instructions | 275.4 G | 261.4 G | -5.1 % |
| packages/validator | instructions | 2,572 M | 1,711 M | -33.5 % |
| packages/zod | compile instructions | 668.7 G | 475.3 G | -28.9 % |
| packages/zod | compile memory | 4,993.6 MB | 3,491.3 MB | -30.1 % |
| strings/heavy | instructions | 526 M | 496 M | -5.7 % |
| strings/template | instructions | 3,516 M | 3,217 M | -8.5 % |

## Compiling

| Program | Time | Instructions | Trend | Peak memory | Trend | Program size |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| language/startup | 0.2 s | 1,191 M | ▂▁▁█ | 55.4 MB | ▁▁▁▁ | 33 KB |
| packages/zod | 11.4 s | 475.3 G | ███▁ | 3,491.3 MB | ▆██▁ | 28.7 MB |
| compile/bundle | 84.6 s | 2,381.7 G | ▁▁▂ | 7,357.3 MB | ▃▃▁ | 53.0 MB |

## All cases

Perry / Node below 1: Perry needs less. The trend is the cost, low is good, newest at the right.

### apps

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| batch | 446 M | ▁▁▁▁ | 20 ms | 27.2 MB | 0.46 |
| buffer_transcode | 969 M | ▁▁▁▁ | 36 ms | 54.0 MB | 0.87 |
| date_format_parse | 551 M | ▁▁▁▁ | 22 ms | 12.8 MB | 0.31 |
| json_parse_1mb | 921 M | ▁▁▂▁ | 36 ms | 53.1 MB | 0.56 |
| json_stringify_1mb | 448 M | ▁▁▁▁ | 20 ms | 33.4 MB | 0.33 |
| map_1m | 1,166 M | ▁▁▁▁ | 49 ms | 82.0 MB | 0.51 |
| object_deep_clone | 148 M | ▂▂▂▁ | 9 ms | 13.6 MB | 0.21 |
| promise_all_chains | 371 M | ▁▁▁▁ | 16 ms | 15.8 MB | 0.48 |
| regex_replace | 1,343 M | ▁▁▁▁ | 66 ms | 14.0 MB | 1.08 |
| string_concat_csv | 338 M | ▁▁▂▁ | 16 ms | 30.5 MB | 0.24 |
| string_split_map_join | 446 M | ▁▁▂▁ | 19 ms | 37.1 MB | 0.38 |
| string_template_interp | 532 M | ▁▁▂▁ | 22 ms | 34.7 MB | 0.29 |

### arrays

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| buffer-bytes | 125 M | ▁▁▁▁▁▁▁▁▁ | 4 ms | 7.4 MB | 0.06 |
| buffer-numbers | 300 M | ▁▁▁▁ | 8 ms | 6.6 MB | 1.20 |
| buffer-text | 3,684 M | ▁▁▁▁ | 107 ms | 63.6 MB | 2.61 |
| data-view | 82 M | ▁▁▁▁ | 3 ms | 6.6 MB | 0.52 |
| grow | 119 M | ▁▁▁▁▁▁▁▁▁ | 6 ms | 41.2 MB | 0.16 |
| map-number-keys | 837 M | ▁▁▁▁ | 26 ms | 17.3 MB | 1.17 |
| map-string-keys | 2,467 M | ▁▁▁▁ | 94 ms | 19.0 MB | 2.17 |
| matrix-multiply | 279 M | ▁▁▁▁▁▁▁▁▁ | 10 ms | 9.6 MB | 0.23 |
| methods | 4,105 M | ▁▁▁▁ | 132 ms | 14.7 MB | 3.15 |
| nested-loops | 198 M | ▁▁▁▁▁▁▁▁▁ | 34 ms | 6.3 MB | 0.23 |
| numeric-downgrade | 394 M | ▁▁▁▁▁▁▁▁▁ | 2 ms | 21.2 MB | 0.34 |
| numeric-elements | 321 M | ████████▁ | 2 ms | 20.8 MB | 0.31 |
| prime-sieve | 120 M | ▁▁▁▁▁▁▁▁▁ | 2 ms | 28.8 MB | 0.15 |
| queue-shift | 377 M | ▁▁▁▁ | 14 ms | 14.5 MB | 0.54 |
| read | 174 M | █████▁▁▁▁ | 5 ms | 82.7 MB | 0.10 |
| set-dedupe | 3,160 M | ▁▁▁▁ | 118 ms | 15.4 MB | 2.35 |
| sort-numbers | 293 M | ███▁ | 14 ms | 13.3 MB | 0.07 |
| sort-objects | 2,644 M | ▁▁▁▁ | 130 ms | 27.5 MB | 0.81 |
| splice | 3,650 M | ▁▁▁▁ | 123 ms | 13.9 MB | 2.90 |
| typed-array-untyped | 7,773 M | ▁▁▁▁ | 387 ms | 6.4 MB | 1.19 |
| write | 189 M | ▁▁▁▁▁▁▁▁▁ | 2 ms | 82.7 MB | 0.11 |

### async

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| await | 2,028 M | ▁▁▁▁ | 53 ms | 13.6 MB | 1.03 |
| file-copy | 3,065 M | ▃▁▂▁ | 258 ms | 59.8 MB | 1.17 |
| file-lines | 2,546 M | ▁▁▂▁ | 89 ms | 54.8 MB | 2.50 |
| file-transform | 1,557 M | ▁▁▂▂ | 73 ms | 63.0 MB | 1.70 |
| generator | 4,045 M | ▁▁▁▁ | 115 ms | 15.3 MB | 5.32 |
| promise-all | 2,874 M | ▁▁▁▁ | 88 ms | 20.8 MB | 3.33 |
| set-immediate | 5,835 M | ▁▁▁▁ | 186 ms | 23.1 MB | 1.10 |

### classes

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| accessors | 946 M | ▁▁▁▁ | 28 ms | 8.4 MB | 1.16 |
| create | 44 M | ▁▁▁▁▁▁▁▂▂ | 1 ms | 8.2 MB | 0.06 |
| dictionary | 3,268 M | ███▁ | 100 ms | 14.3 MB | 1.55 |
| inheritance | 4,208 M | ▁▁▁▁ | 108 ms | 24.2 MB | 1.06 |
| method-calls | 128 M | ▁▁▁▁▁▁▁▂▁ | 6 ms | 8.5 MB | 0.17 |
| object-spread | 6,021 M | ▁▁▂▁ | 189 ms | 30.5 MB | 9.22 |
| private | 2,021 M | ▁▁▁▁ | 49 ms | 11.8 MB | 10.44 |
| property-access | 124 M | ████████▁ | 3 ms | 13.8 MB | 0.14 |

### gc

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| binary-trees | 50 M | ▁▁▁▁▁▁▂▁▁ | 2 ms | 8.3 MB | 0.07 |
| short-lived | 148 M | ▁▁▁▁▁▁▁▁▁ | 3 ms | 13.2 MB | 0.16 |
| survivors | 982 M | ▁▁▂▁ | 34 ms | 97.2 MB | 1.71 |

### http

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| fetch | 1,153 M | ▂▂▂▁ | 167 ms | 35.3 MB | 0.48 |
| hello | 2,715 M | ▁▂▁▁ | 152 ms | 27.8 MB | 2.12 |
| http2 | 2,270 M | ▁▁▂▁ | 133 ms | 29.2 MB | 1.31 |
| json | 4,662 M | ▃▃▄▁ | 222 ms | 61.5 MB | 1.29 |

### json

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| readonly-indexed | 1,411 M | ▁▁▁▁▁▁▁▁▁ | 49 ms | 61.6 MB | 0.33 |
| readonly | 1,386 M | ▁▁▁▁▁▁▁▁▁ | 48 ms | 61.1 MB | 0.32 |
| roundtrip | 2,251 M | ▁▁▁▁▁▁▁▁▁ | 81 ms | 50.3 MB | 0.41 |
| typed-roundtrip | 2,250 M | ▁▁▁▁▁▁▁▁▁ | 79 ms | 50.2 MB | 0.41 |

### language

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| closure-call | 177 M | ▁▁▁▁▁▁▁▁▁ | 24 ms | 5.9 MB | 0.11 |
| date-format | 9,912 M | ▁▁▁▁ | 336 ms | 13.3 MB | 0.46 |
| event-emitter | 2,782 M | ▁▁▁▁ | 80 ms | 13.5 MB | 6.73 |
| fibonacci | 6,154 M | ▁▁▁▁▁▁▁▁▁ | 259 ms | 5.9 MB | 0.35 |
| generator | 6,978 M | ▁▁▁▁ | 186 ms | 15.0 MB | 0.84 |
| harmonic-sum | 196 M | ▁▁▁▁▁▁▁▁▁ | 25 ms | 6.0 MB | 0.19 |
| int-arithmetic | 134 M | ▁▁▁▁▁▁▁▁▁ | 3 ms | 6.5 MB | 0.06 |
| loop-data-dependent | 1,027 M | █████▁▁▁▁ | 114 ms | 5.8 MB | 0.36 |
| mandelbrot | 149 M | ▁▁▁▁▁▁▁▂▁ | 12 ms | 5.9 MB | 0.19 |
| modulo-loop | 527 M | ▁▁▁▁▁▁▁▁▁ | 87 ms | 6.0 MB | 0.40 |
| modulo-sum | 477 M | ▁▁▁▁▁▁▁▂▁ | 48 ms | 5.9 MB | 0.16 |
| sha256 | 232 M | ▁▁▂▂ | 12 ms | 17.3 MB | 0.57 |
| startup | 12 M | ▁▂▁▁▂▂▂▃▃ | 6 ms | 1.8 MB | 0.02 |
| throw-catch | 1,583 M | ▁▁▁▁ | 58 ms | 13.8 MB | 0.34 |

### packages

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| commander | 1,194 M | ▂▂▂▁ | 53 ms | 21.9 MB | 6.57 |
| date-fns | 2,411 M | ▁▁▁▁ | 98 ms | 16.3 MB | 4.85 |
| dayjs | 1,364 M | ▁▁▁▁ | 58 ms | 24.6 MB | 3.18 |
| fastify | 2,729 M | ▂▂▃▁ | 165 ms | 61.5 MB | 3.48 |
| jsonwebtoken | 367 M | ▁▁▁▁ | 20 ms | 30.8 MB | 0.73 |
| lru-cache | 4,194 M | ▁▁▁▁ | 131 ms | 24.2 MB | 8.02 |
| qs | 2,291 M | ▅▅▅▁ | 92 ms | 28.9 MB | 2.01 |
| uuid | 175 M | ███▁ | 7 ms | 17.3 MB | 0.71 |
| validator | 1,711 M | ███▁ | 71 ms | 33.0 MB | 3.21 |
| zod | 2,368 M | ▁▁▂▁ | 103 ms | 35.2 MB | 14.42 |

### size

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| async | 35 M | ▁▁▁▁ | 7 ms | 10.1 MB | 0.06 |
| cli | 30 M | ▁▁▁▁ | 6 ms | 10.1 MB | 0.05 |
| json | 28 M | ▁▁▂▂ | 5 ms | 8.5 MB | 0.05 |
| loop | 27 M | ▁▁▂▁ | 5 ms | 6.0 MB | 0.04 |

### strings

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| concat | 78 M | ▇▇▇▇█▁▁▁▁ | 2 ms | 8.4 MB | 0.07 |
| heavy | 496 M | ▃▄▃▃▁▁▁▃▁ | 16 ms | 13.3 MB | 0.39 |
| regexp-exec | 7,202 M | ▁▁▁▁ | 238 ms | 14.7 MB | 6.97 |
| regexp-replace | 5,258 M | ▁▁▁▁ | 196 ms | 14.6 MB | 2.66 |
| split-join | 4,167 M | ▁▁▂▁ | 133 ms | 14.2 MB | 1.35 |
| template | 3,217 M | ▁▁▄▁ | 88 ms | 13.2 MB | 7.24 |
| unicode-scan | 947 M | ▁▁▁▃ | 31 ms | 13.8 MB | 4.50 |
