`events.on()` now rejects one `next()` with the emitted error after queued events drain and removes its listeners when iteration ends.
