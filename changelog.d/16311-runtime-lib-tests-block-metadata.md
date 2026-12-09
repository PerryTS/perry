The `perry-runtime` unit tests compile and pass again on macOS: the z8 stream
churn test scales its workload by whole MiB of block rounded up, and the Apple
arena tests assert the in-band block metadata layout (usable bytes start
`META` past the region base, release covers the metadata too).
