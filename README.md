# Perry benchmarks

2026-12-28 23:04 UTC, commit `3d1224f3c7`, perry-dev build, Apple M5 Pro, 18 cores, Darwin 27.0.0, Node 26.12.1. 95 cases, median of 3 runs.

A development build on one Mac: the times are not those of a release.

## Slower since the last run

Nothing.

## Faster since the last run

| Case | What | Before | Now | Change |
| --- | ---: | ---: | ---: | ---: |
| arrays/map-string-keys | memory | 25.2 MB | 18.8 MB | -25.4 % |
| async/await | memory | 17.5 MB | 13.4 MB | -23.3 % |
| async/file-copy | instructions | 3,201 M | 3,095 M | -3.3 % |

## Compiling

| Program | Time | Instructions | Trend | Peak memory | Trend | Program size |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| language/startup | 0.2 s | 958 M | ▁▁ | 55.8 MB | ▁▁ | 33 KB |
| packages/zod | 40.5 s | 667.4 G | ▁▁ | 5,014.4 MB | ▁▅ | 28.5 MB |
| compile/bundle | 86.8 s | 2,346.1 G |  | 7,855.1 MB |  | 52.7 MB |

## All cases

Perry / Node below 1: Perry needs less. The trend is the cost, low is good, newest at the right.

### apps

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| batch | 448 M | ▁▁ | 36 ms | 27.5 MB | 0.43 |
| buffer_transcode | 971 M | ▁▁ | 41 ms | 53.2 MB | 0.87 |
| date_format_parse | 553 M | ▁▁ | 25 ms | 12.7 MB | 0.31 |
| json_parse_1mb | 929 M | ▁▁ | 41 ms | 53.0 MB | 0.57 |
| json_stringify_1mb | 449 M | ▁▁ | 22 ms | 33.5 MB | 0.33 |
| map_1m | 1,170 M | ▁▁ | 65 ms | 81.7 MB | 0.51 |
| object_deep_clone | 154 M | ▁▁ | 9 ms | 13.2 MB | 0.22 |
| promise_all_chains | 371 M | ▁▁ | 17 ms | 15.6 MB | 0.47 |
| regex_replace | 1,342 M | ▁▁ | 72 ms | 13.9 MB | 1.08 |
| string_concat_csv | 339 M | ▁▁ | 17 ms | 30.5 MB | 0.24 |
| string_split_map_join | 449 M | ▁▁ | 20 ms | 37.2 MB | 0.38 |
| string_template_interp | 533 M | ▁▁ | 24 ms | 34.6 MB | 0.29 |

### arrays

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| buffer-bytes | 125 M | ▁▁▁▁▁▁▁ | 5 ms | 7.4 MB | 0.06 |
| buffer-numbers | 300 M | ▁▁ | 8 ms | 6.7 MB | 1.20 |
| buffer-text | 3,712 M | ▁▁ | 112 ms | 63.4 MB | 2.63 |
| data-view | 82 M | ▁▁ | 4 ms | 6.6 MB | 0.47 |
| grow | 119 M | ▁▁▁▁▁▁▁ | 6 ms | 41.1 MB | 0.16 |
| map-number-keys | 837 M | ▁▁ | 27 ms | 16.9 MB | 1.18 |
| map-string-keys | 2,489 M | ▁▁ | 96 ms | 18.8 MB | 2.18 |
| matrix-multiply | 279 M | ▁▁▁▁▁▁▁ | 10 ms | 9.7 MB | 0.22 |
| methods | 4,131 M | ▁▁ | 138 ms | 14.6 MB | 3.16 |
| nested-loops | 198 M | ▁▁▁▁▁▁▁ | 37 ms | 6.3 MB | 0.24 |
| numeric-downgrade | 394 M | ▁▁▁▁▁▁▁ | 3 ms | 21.2 MB | 0.34 |
| numeric-elements | 1,022 M | ▁▁▁▁▁▁▁ | 7 ms | 20.6 MB | 0.98 |
| prime-sieve | 120 M | ▁▁▁▁▁▁▁ | 2 ms | 28.7 MB | 0.15 |
| queue-shift | 381 M | ▁▁ | 15 ms | 14.5 MB | 0.54 |
| read | 174 M | █████▁▁ | 5 ms | 82.6 MB | 0.10 |
| set-dedupe | 3,162 M | ▁▁ | 127 ms | 15.4 MB | 2.35 |
| sort-numbers | 2,062 M | ▁▁ | 88 ms | 37.9 MB | 0.47 |
| sort-objects | 2,644 M | ▁▁ | 125 ms | 27.4 MB | 0.81 |
| splice | 3,668 M | ▁▁ | 127 ms | 13.8 MB | 2.91 |
| typed-array-untyped | 7,782 M | ▁▁ | 409 ms | 6.3 MB | 1.20 |
| write | 189 M | ▁▁▁▁▁▁▁ | 2 ms | 82.6 MB | 0.11 |

### async

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| await | 2,028 M | ▁▁ | 55 ms | 13.4 MB | 1.02 |
| file-copy | 3,095 M | ▂▁ | 247 ms | 60.6 MB | 1.21 |
| file-lines | 2,566 M | ▁▁ | 92 ms | 54.8 MB | 2.51 |
| file-transform | 1,513 M | ▁▁ | 72 ms | 63.0 MB | 1.67 |
| generator | 4,058 M | ▁▁ | 119 ms | 15.0 MB | 5.36 |
| promise-all | 2,888 M | ▁▁ | 90 ms | 21.5 MB | 3.30 |
| set-immediate | 5,807 M | ▁▁ | 194 ms | 23.0 MB | 1.10 |

### classes

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| accessors | 946 M | ▁▁ | 28 ms | 8.6 MB | 1.18 |
| create | 44 M | ▁▁▁▁▁▁▁ | 2 ms | 8.3 MB | 0.06 |
| dictionary | 4,911 M | ▁▁ | 160 ms | 15.0 MB | 2.33 |
| inheritance | 4,208 M | ▁▁ | 113 ms | 24.1 MB | 1.05 |
| method-calls | 128 M | ▁▁▁▁▁▁▁ | 7 ms | 8.5 MB | 0.17 |
| object-spread | 6,062 M | ▁▁ | 195 ms | 30.1 MB | 9.40 |
| private | 2,022 M | ▁▁ | 54 ms | 11.5 MB | 9.37 |
| property-access | 660 M | ▁▁▁▁▁▁▁ | 24 ms | 14.5 MB | 0.75 |

### gc

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| binary-trees | 50 M | ▁▁▁▁▁▁▂ | 2 ms | 8.3 MB | 0.07 |
| short-lived | 148 M | ▁▁▁▁▁▁▁ | 4 ms | 12.9 MB | 0.16 |
| survivors | 985 M | ▁▁ | 42 ms | 96.9 MB | 1.21 |

### http

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| fetch | 1,196 M | ▁▁ | 208 ms | 35.1 MB | 0.49 |
| hello | 2,747 M | ▁▂ | 365 ms | 27.8 MB | 2.14 |
| http2 | 2,296 M | ▁▁ | 193 ms | 29.2 MB | 1.33 |
| json | 4,962 M | ▁▁ | 293 ms | 61.2 MB | 1.37 |

### json

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| readonly-indexed | 1,415 M | ▁▁▁▁▁▁▁ | 76 ms | 61.4 MB | 0.33 |
| readonly | 1,390 M | ▁▁▁▁▁▁▁ | 71 ms | 61.1 MB | 0.32 |
| roundtrip | 2,251 M | ▁▁▁▁▁▁▁ | 124 ms | 50.4 MB | 0.42 |
| typed-roundtrip | 2,251 M | ▁▁▁▁▁▁▁ | 121 ms | 50.0 MB | 0.41 |

### language

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| closure-call | 177 M | ▁▁▁▁▁▁▁ | 29 ms | 6.0 MB | 0.11 |
| date-format | 9,913 M | ▁▁ | 404 ms | 13.1 MB | 0.46 |
| event-emitter | 2,750 M | ▁▁ | 125 ms | 13.3 MB | 6.76 |
| fibonacci | 6,153 M | ▁▁▁▁▁▁▁ | 266 ms | 5.9 MB | 0.35 |
| generator | 6,981 M | ▁▁ | 453 ms | 14.8 MB | 0.84 |
| harmonic-sum | 196 M | ▁▁▁▁▁▁▁ | 34 ms | 5.9 MB | 0.19 |
| int-arithmetic | 134 M | ▁▁▁▁▁▁▁ | 5 ms | 6.4 MB | 0.06 |
| loop-data-dependent | 1,027 M | █████▁▁ | 159 ms | 5.9 MB | 0.37 |
| mandelbrot | 149 M | ▁▁▁▁▁▁▁ | 17 ms | 6.0 MB | 0.19 |
| modulo-loop | 527 M | ▁▁▁▁▁▁▁ | 127 ms | 6.0 MB | 0.40 |
| modulo-sum | 477 M | ▁▁▁▁▁▁▁ | 67 ms | 6.0 MB | 0.16 |
| sha256 | 225 M | ▁▁ | 12 ms | 17.0 MB | 0.56 |
| startup | 12 M | ▁▂▁▁▂▂▂ | 7 ms | 1.7 MB | 0.02 |
| throw-catch | 1,578 M | ▁▁ | 70 ms | 13.6 MB | 0.34 |

### packages

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| commander | 1,238 M | ▁▁ | 71 ms | 22.0 MB | 6.63 |
| date-fns | 2,397 M | ▁▁ | 142 ms | 16.2 MB | 5.88 |
| dayjs | 1,368 M | ▁▁ | 64 ms | 24.6 MB | 3.19 |
| fastify | 2,810 M | ▁▁ | 380 ms | 61.3 MB | 3.51 |
| jsonwebtoken | 367 M | ▁▁ | 31 ms | 31.1 MB | 0.74 |
| lru-cache | 4,191 M | ▁▁ | 208 ms | 24.2 MB | 7.84 |
| qs | 2,569 M | ▁▁ | 118 ms | 31.8 MB | 2.21 |
| uuid | 307 M | ▁▁ | 12 ms | 17.7 MB | 1.27 |
| validator | 2,534 M | ▁▁ | 110 ms | 33.3 MB | 4.67 |
| zod | 2,369 M | ▁▁ | 129 ms | 35.3 MB | 14.65 |

### size

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| async | 35 M | ▁▁ | 8 ms | 10.1 MB | 0.06 |
| cli | 30 M | ▁▁ | 6 ms | 10.2 MB | 0.05 |
| json | 28 M | ▁▁ | 6 ms | 8.4 MB | 0.05 |
| loop | 26 M | ▁▁ | 6 ms | 5.9 MB | 0.04 |

### strings

| Case | Instructions | Trend | Time | Memory | Perry / Node |
| --- | ---: | ---: | ---: | ---: | ---: |
| concat | 77 M | ▇▇▇▇█▁▁ | 3 ms | 8.3 MB | 0.07 |
| heavy | 497 M | ▃▃▃▃▁▁▁ | 16 ms | 13.3 MB | 0.40 |
| regexp-exec | 7,205 M | ▁▁ | 274 ms | 14.5 MB | 7.03 |
| regexp-replace | 5,233 M | ▁▁ | 201 ms | 14.3 MB | 2.63 |
| split-join | 4,165 M | ▁▁ | 143 ms | 14.1 MB | 1.35 |
| template | 3,217 M | ▁▁ | 88 ms | 13.1 MB | 7.47 |
| unicode-scan | 902 M | ▁▁ | 33 ms | 13.6 MB | 3.86 |
