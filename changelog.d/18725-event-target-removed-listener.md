An `EventTarget` listener that removes a later listener and drops the last reference to it no longer lets the running dispatch read the freed listener record.
