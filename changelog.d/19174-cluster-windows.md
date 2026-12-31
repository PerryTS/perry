`cluster` works on Windows for `net`, `http`, `https` and `http2` servers: the
workers share the primary's listening socket. As in Node, the system picks the
worker by default there, and `cluster.schedulingPolicy = cluster.SCHED_RR` makes
the primary hand the connections round.
