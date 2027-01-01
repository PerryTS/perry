**Fixed** a computed read of an absent key on an object without a keys array,
such as `new Object()["0"]`, which loaded through a null pointer in the runtime
(undefined behaviour).
