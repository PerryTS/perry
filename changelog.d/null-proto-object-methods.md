On an object without a prototype (`Object.create(null)`), `isPrototypeOf`, `__defineGetter__`, `__defineSetter__`, `__lookupGetter__` and `__lookupSetter__` are absent: a call throws a TypeError.
