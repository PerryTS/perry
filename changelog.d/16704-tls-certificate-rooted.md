`TLSSocket.getPeerCertificate()` and `getCertificate()` no longer build the
certificate object unrooted: a garbage collection during construction could
move or free it. They now use the runtime's rooted certificate builder, and
the unrooted perry-stdlib copy is removed.
