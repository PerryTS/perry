A regular expression literal evaluated again in a worker reuses the matcher
data of its first evaluation there, as it already did on the main thread. Each
worker keeps its own data per literal; before, every evaluation built the
pattern and flag strings and asked the compile cache (#17618).
