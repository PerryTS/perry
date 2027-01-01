### Changed
- A garbage collection keeps only the objects that still wait to be scanned on its work list. A linked list of 4 million objects needs about 50 MB less memory at its peak.
