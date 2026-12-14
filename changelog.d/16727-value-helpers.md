Runtime modules use the shared NaN-box pointer helpers instead of private
copies, and the shared `object_ptr_from_value` rejects handle-band ids before a
header read. `util.MIMEType` internals now also require an object GC type.
