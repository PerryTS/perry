`ERR_OUT_OF_RANGE` messages from buffer, dgram, net, events, process and
`util` print the received value the way Node does (`-0` kept, `_` separators
past 2^32) through one formatter instead of nine diverging copies.
