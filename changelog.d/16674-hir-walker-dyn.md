The compiler builds faster and the `perry` binary is about 3.8 MB smaller: the HIR expression walker keeps one copy of its match instead of one per caller closure.
