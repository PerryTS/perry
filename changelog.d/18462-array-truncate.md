`array.length = n` costs what it removes instead of reading every element that stays. Dropping the elements of a 100,000-object stack one by one with `length` takes 528 times fewer instructions.
