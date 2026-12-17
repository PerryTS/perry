Native UI: an `onStateChange` or `onTimeUpdate` callback can call `perry/media` functions. It aborted the program on every platform, also when a garbage collection ran inside the callback.
