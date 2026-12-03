`Response.prototype.textStream()` reads the response body stream id through `RsRef::from_bits`, so the workspace compiles again after the streams change that stores it as raw bits.
