Memory that a program has let go is given back sooner while the concurrent marker is on: unused room inside an object, a table or a string no longer keeps other values alive.
A `Map` or `Set` that grows, and a native handle that is disposed of, keep the values they held safe while a marking cycle runs.
