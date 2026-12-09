- **`--target web`: `[o].join()` runs `o`'s own `toString`.** Joining an array
  whose element is an object literal with a `toString` or `valueOf` method
  threw `TypeError: Cannot convert object to primitive value`, because the
  host's join cannot call a Perry closure. The join bridge now hands such an
  element to the host as the conversion view `String()` keys already use, joins
  a nested array the same way, and keeps the host's rule that a cyclic
  reference joins as `""`.
