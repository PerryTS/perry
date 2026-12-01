Windows: a perry/ui app no longer spins a full core and ignores keyboard and
mouse input. The UI pump woke itself on every pass (a runtime notify posted
the wake message that ran the pump again); it now turns the I/O loop without
the notify.
