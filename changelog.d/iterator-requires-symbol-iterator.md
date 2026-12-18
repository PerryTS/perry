Synchronous iteration (for-of, yield*, array destructuring and spread) throws a TypeError when Symbol.iterator is missing, nullish or not callable, instead of calling an own next() method.
