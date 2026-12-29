- fix(runtime): reading, defining and reviving the properties of an object with very many keys,
  `Map.groupBy` and `querystring.parse` take time in proportion to the size of their input.
- fix(querystring): `parse` and `stringify` keep their values while a custom codec allocates.
