- **`concat` keeps every argument when a spreadable getter collects.** An
  `@@isConcatSpreadable` getter that triggered a moving collection could make
  `Array.prototype.concat` drop the following argument; the result array and
  the argument are now rooted across that read.
