`+` between a proven Number and an integer typed-array read, or a local that
holds one, is a plain floating-point addition. The read is a Number or
`undefined`, which counts as NaN, so the addition can never concatenate; it no
longer tests type tags or keeps a call to the dynamic `+`. Any operand that may
be something else is unchanged. `PERRY_ADD_NUMBER=0` turns this off.
