- **`push()` on a frozen array reports the read-only `length`.** A 
  zero-argument push threw the non-extensible message; sealed and 
  non-extensible arrays now throw on a push with arguments, as in Node.
