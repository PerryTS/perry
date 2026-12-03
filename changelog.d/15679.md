`URLSearchParams` methods resolve their receiver by its native brand first, then
by the subclass backing stored as an own property, with no key string and no
prototype-chain walk; the brand key is compared in place. Next.js `/` costs
0.93% fewer instructions per request.
