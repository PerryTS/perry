`JSON.stringify` no longer builds a Rust `&str` over a string that holds a
lone surrogate (WTF-8 bytes such as `ED A0 80` are not UTF-8, so that borrow
was undefined behaviour). `json::str_from_header` now returns a `&str` only
for bytes it can prove are UTF-8, and the string serializers quote WTF-8 bytes
directly, so values, keys, `toJSON`/replacer keys and PropertyList keys still
print `\ud800`. A gap string (`JSON.stringify(v, null, gap)`) or a
`JSON.rawJSON` text holding a lone surrogate now becomes U+FFFD.
