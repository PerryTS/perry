- fix(crypto): `createPublicKey` returns a KeyObject for every public key and certificate,
  also of a kind Perry cannot use and with other text around it; such a key refuses every use.
- fix(http): header values, chunks, names and listeners of another type than the function takes
  throw or are converted as Node does.
- fix(classes): `super()` in an arrow function runs the field initializers of the class.
