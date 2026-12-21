An array store just past a length that has no dense backing, such as
`a[2147483647] = 5; a[2147483649] = 7` or `a.length = 2 ** 31; a[2 ** 31] = 1`,
stays a sparse element instead of throwing `RangeError: Invalid array length`,
and no longer grows a dense store that hides an earlier sparse element.
