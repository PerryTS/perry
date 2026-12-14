- **A field read admitted through a literal family picks that family's slot.**
  A checked read over several classes selected the slot by class id alone, so
  an object of a literal family (class id 0, tagged by its layout word) read
  the default arm's slot; `r.done` of an iterator result then read `value`.
