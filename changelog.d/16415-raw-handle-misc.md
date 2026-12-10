Promise, EventTarget, Map, regex, string and shape runtime paths carry no new raw-handle debt; pointers that must survive an allocating call are re-read through `across_*`.
