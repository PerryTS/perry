Internal: the wpfacts switches added since Dec 7 (`PERRY_FACTS_ARGSBIRTH`,
`ARGSRUN`, `ASYNCRES`, `CONSTSRC`, `DYNSRC`, `EEDECLARED`, `FBBIND`,
`FBONERUN`, `FBWALK`, `LAZYDST`, `LITPOS`, `ORDER`, `THROWEXT`, `U8OWN`,
`WEBS`, `WEBS_SABOTAGE`) key the build caches, so an object compiled with a
rule off is never reused with it on; `PERRY_FACTS_WEBS_MISS` only prints and
is declared a non-cache input.
