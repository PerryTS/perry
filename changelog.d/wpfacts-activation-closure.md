- **Whole-program analysis continues when it reaches another function.**
  The precise solve prepares dormant function bodies with the rest of the
  program and delivers their constraints when needed. A newly reached body
  no longer causes the compiler to solve the whole program again.
