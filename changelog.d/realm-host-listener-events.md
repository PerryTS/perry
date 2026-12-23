fix(realm): `session.post` of `node:inspector` and `cluster.setupPrimary` declare the events they deliver to listeners

A listener of an inspector session's notifications, or of the cluster's `setup` event, was compiled as never called.
