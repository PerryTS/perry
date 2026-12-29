`slice` and `concat` copy faster when the source array already states the kind of its elements. `concat` now prepares all its sources before it copies the first one.
