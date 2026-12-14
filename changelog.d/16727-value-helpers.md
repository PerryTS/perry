Runtime modules use the shared NaN-box pointer helpers instead of private
copies; the shared `object_ptr_from_value` rejects handle-band ids before a
header read. No behavior change for real heap values.
