// HWS hook: js_runtime_install_intl_display_names
// HWS prefixes: perry_runtime::intl::display_names::cldr_name|perry_runtime::intl::display_names_data::|perry_runtime::intl::cldr::DISPLAY_NAMES|perry_runtime::intl::cldr::DATE_FIELDS
console.log(new Intl.DisplayNames(["en"], { type: "region" }).of("US"));
