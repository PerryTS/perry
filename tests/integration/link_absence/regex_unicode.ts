// HWS hook: js_runtime_install_regex_unicode
// HWS prefixes: perex::properties::contains_data
console.log(/\p{L}+/u.test("é"), "aé1".replace(/\p{Lu}|\p{Ll}/gu, "*"));
