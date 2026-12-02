Native payload lookups on net sockets and other native payload objects read
inline slot 0 directly when the object shape records the private payload key
there. Adding properties preserves this lookup.
