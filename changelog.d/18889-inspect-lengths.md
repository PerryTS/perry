`util.inspect` and `console.*` read `maxArrayLength` and `breakLength`: an array, a typed array, a Map or a Set
shows 100 items by default and then "... n more items", and an object, a Map or a Set breaks over several lines
by Node's width rule. The lines of a value inside a Map or a Set are indented under their entry.
`console.dir` reads its options also when it is called through a value.
