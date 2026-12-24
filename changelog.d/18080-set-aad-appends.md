A second `setAAD()` adds to the additional authenticated data of an AEAD cipher or decipher; it replaced the data of the call before, which was then not authenticated. `setAAD()` on a mode without authentication, such as CBC, throws `ERR_CRYPTO_INVALID_STATE`.

Data sealed with more than one `setAAD()` call by an earlier version opens with the data of the last call only.
