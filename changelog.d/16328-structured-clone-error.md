- **Host structured-clone object checks share one ownership test.**
  `perry_host_object_is_ordinary_v1` and
  `perry_host_object_is_structured_ordinary_v1` now use the same
  host-ownership and regular-object check; the Map/Set entry pushes use the
  scoped rooted-handle accessor. No behavior change.
