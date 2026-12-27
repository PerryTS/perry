//! `ciphers`, `sigalgs`, `ecdhCurve` and `secureOptions`: from the text OpenSSL
//! takes to the TLS code points a connection may use.
//!
//! A name that OpenSSL knows and rustls does not have is left out, as if the
//! peer did not support it. A list with nothing left throws.

/// How an option fails: Node's `err.code`, none for a plain `Error`, and a text.
pub(super) type Refusal = (Option<&'static str>, String);

/// The code points of one option, in order of preference.
pub(super) type CodePoints = Vec<u16>;

struct Suite {
    code: u16,
    name: &'static str,
    /// The aliases of OpenSSL that cover it, besides those of every suite.
    aliases: &'static [&'static str],
}

/// The TLS 1.2 suites, in OpenSSL's order.
const TLS12_SUITES: [Suite; 6] = [
    Suite {
        code: 0xC02C,
        name: "ECDHE-ECDSA-AES256-GCM-SHA384",
        aliases: &["ECDSA", "aECDSA", "AES", "AES256", "AESGCM", "FIPS"],
    },
    Suite {
        code: 0xC030,
        name: "ECDHE-RSA-AES256-GCM-SHA384",
        aliases: &["aRSA", "AES", "AES256", "AESGCM", "FIPS"],
    },
    Suite {
        code: 0xCCA9,
        name: "ECDHE-ECDSA-CHACHA20-POLY1305",
        aliases: &["ECDSA", "aECDSA", "CHACHA20"],
    },
    Suite {
        code: 0xCCA8,
        name: "ECDHE-RSA-CHACHA20-POLY1305",
        aliases: &["aRSA", "CHACHA20"],
    },
    Suite {
        code: 0xC02B,
        name: "ECDHE-ECDSA-AES128-GCM-SHA256",
        aliases: &["ECDSA", "aECDSA", "AES", "AES128", "AESGCM", "FIPS"],
    },
    Suite {
        code: 0xC02F,
        name: "ECDHE-RSA-AES128-GCM-SHA256",
        aliases: &["aRSA", "AES", "AES128", "AESGCM", "FIPS"],
    },
];

const EVERY_SUITE: [&str; 9] = [
    "ALL", "DEFAULT", "HIGH", "ECDHE", "EECDH", "kECDHE", "kEECDH", "ECDH", "TLSv1.2",
];

const TLS13_SUITES: [(u16, &str); 3] = [
    (0x1302, "TLS_AES_256_GCM_SHA384"),
    (0x1303, "TLS_CHACHA20_POLY1305_SHA256"),
    (0x1301, "TLS_AES_128_GCM_SHA256"),
];

impl Suite {
    /// `ECDHE+AESGCM` is what both cover.
    fn is_in(&self, selector: &str) -> bool {
        selector
            .split('+')
            .all(|it| it == self.name || self.aliases.contains(&it) || EVERY_SUITE.contains(&it))
    }

    fn strength(&self) -> u16 {
        if self.aliases.contains(&"AES128") {
            128
        } else {
            256
        }
    }
}

/// `ciphers`: its TLS 1.2 suites, and those of TLS 1.3 when it names any.
#[derive(Debug, PartialEq)]
pub(super) struct Ciphers {
    /// Empty when the list names TLS 1.3 suites alone, which drops TLS 1.2.
    pub tls12: CodePoints,
    /// `None` leaves the default ones.
    pub tls13: Option<CodePoints>,
}

impl Ciphers {
    pub fn all(&self) -> CodePoints {
        let default = || TLS13_SUITES.iter().map(|(code, _)| *code).collect();
        let mut all = self.tls13.clone().unwrap_or_else(default);
        all.extend(&self.tls12);
        all
    }
}

fn no_cipher_match() -> Refusal {
    (
        Some("ERR_SSL_NO_CIPHER_MATCH"),
        "error:0A0000B9:SSL routines::no cipher match".into(),
    )
}

pub(super) fn ciphers(list: &str) -> Result<Ciphers, Refusal> {
    let (newer, older): (Vec<_>, Vec<_>) = list
        .split(':')
        .filter(|it| !it.is_empty())
        .partition(|it| it.starts_with("TLS_") || it.starts_with("!TLS_"));
    if newer.is_empty() && older.is_empty() {
        let parts: Vec<_> = list.split(':').map(|_| "''").collect();
        return Err((
            Some("ERR_INVALID_ARG_VALUE"),
            format!(
                "The property 'options.ciphers' is invalid. Received [ {} ]",
                parts.join(", ")
            ),
        ));
    }
    let tls13: CodePoints = newer
        .iter()
        .filter_map(|name| TLS13_SUITES.iter().find(|(_, it)| it == name))
        .map(|(code, _)| *code)
        .collect();
    if tls13.is_empty() && !newer.is_empty() {
        return Err(no_cipher_match());
    }
    let tls12 = older_ciphers(&older.join(":"))?;
    // Beside a TLS 1.3 suite, names that rustls lacks only drop TLS 1.2.
    if tls12.is_empty() && newer.is_empty() {
        return Err(no_cipher_match());
    }
    Ok(Ciphers {
        tls12,
        tls13: (!newer.is_empty()).then_some(tls13),
    })
}

/// OpenSSL's cipher string: each rule adds, removes or moves suites.
fn older_ciphers(list: &str) -> Result<CodePoints, Refusal> {
    let mut left: Vec<&Suite> = TLS12_SUITES.iter().collect();
    let mut chosen: Vec<&Suite> = Vec::new();
    for rule in list.split([':', ',', ';', ' ']).filter(|it| !it.is_empty()) {
        // `DEFAULT@SECLEVEL=1` is two rules.
        let (selector, command) = match rule.split_once('@') {
            Some((selector, command)) => (selector, Some(command)),
            None => (rule, None),
        };
        let (action, selector) = match selector.as_bytes().first() {
            Some(b'!' | b'-' | b'+') => selector.split_at(1),
            _ => ("", selector),
        };
        let covered = |it: &&Suite| !selector.is_empty() && it.is_in(selector);
        match action {
            "!" => {
                left.retain(|it| !covered(it));
                chosen.retain(|it| !covered(it));
            }
            "-" => chosen.retain(|it| !covered(it)),
            "+" => chosen.sort_by_key(covered),
            _ => {
                for suite in left.iter().filter(|it| covered(it)) {
                    if !chosen.iter().any(|it| it.code == suite.code) {
                        chosen.push(suite);
                    }
                }
            }
        }
        match command.map(|it| it.strip_prefix("SECLEVEL=").ok_or(it)) {
            None | Some(Ok("0" | "1" | "2")) => {}
            Some(Err("STRENGTH")) => chosen.sort_by_key(|it| std::cmp::Reverse(it.strength())),
            Some(Ok(level @ ("3" | "4" | "5"))) => {
                return Err((
                    Some("ERR_FEATURE_UNAVAILABLE_ON_PLATFORM"),
                    format!("Perry does not support the security level {level} of \"ciphers\""),
                ));
            }
            Some(_) => {
                return Err((
                    Some("ERR_SSL_INVALID_COMMAND"),
                    "error:0A000118:SSL routines::invalid command".into(),
                ));
            }
        }
    }
    Ok(chosen.iter().map(|it| it.code).collect())
}

/// The signature algorithms OpenSSL knows; zero for those rustls cannot check.
const SIGNATURES: [(&str, u16); 47] = [
    ("ecdsa_secp256r1_sha256", 0x0403),
    ("ecdsa+sha256", 0x0403),
    ("ecdsa_secp384r1_sha384", 0x0503),
    ("ecdsa+sha384", 0x0503),
    ("ed25519", 0x0807),
    ("rsa_pss_rsae_sha256", 0x0804),
    ("rsa-pss+sha256", 0x0804),
    ("pss+sha256", 0x0804),
    ("rsa_pss_rsae_sha384", 0x0805),
    ("rsa-pss+sha384", 0x0805),
    ("pss+sha384", 0x0805),
    ("rsa_pss_rsae_sha512", 0x0806),
    ("rsa-pss+sha512", 0x0806),
    ("pss+sha512", 0x0806),
    ("rsa_pkcs1_sha256", 0x0401),
    ("rsa+sha256", 0x0401),
    ("rsa_pkcs1_sha384", 0x0501),
    ("rsa+sha384", 0x0501),
    ("rsa_pkcs1_sha512", 0x0601),
    ("rsa+sha512", 0x0601),
    ("ecdsa_secp521r1_sha512", 0x0603),
    ("ecdsa+sha512", 0x0603),
    ("ed448", 0),
    ("rsa_pss_pss_sha256", 0),
    ("rsa_pss_pss_sha384", 0),
    ("rsa_pss_pss_sha512", 0),
    ("ecdsa_brainpoolp256r1tls13_sha256", 0),
    ("ecdsa_brainpoolp384r1tls13_sha384", 0),
    ("ecdsa_brainpoolp512r1tls13_sha512", 0),
    ("ecdsa_sha224", 0),
    ("ecdsa+sha224", 0),
    ("ecdsa_sha1", 0),
    ("ecdsa+sha1", 0),
    ("rsa_pkcs1_sha224", 0),
    ("rsa+sha224", 0),
    ("rsa_pkcs1_sha1", 0),
    ("rsa+sha1", 0),
    ("dsa_sha256", 0),
    ("dsa+sha256", 0),
    ("dsa+sha384", 0),
    ("dsa+sha512", 0),
    ("dsa+sha224", 0),
    ("dsa_sha1", 0),
    ("dsa+sha1", 0),
    ("mldsa44", 0),
    ("mldsa65", 0),
    ("mldsa87", 0),
];

/// The groups OpenSSL knows; zero for those rustls does not have.
const GROUPS: [(&str, u16); 25] = [
    ("x25519", 29),
    ("p-256", 23),
    ("prime256v1", 23),
    ("secp256r1", 23),
    ("p-384", 24),
    ("secp384r1", 24),
    ("p-521", 0),
    ("secp521r1", 0),
    ("x448", 0),
    ("secp256k1", 0),
    ("brainpoolp256r1", 0),
    ("brainpoolp384r1", 0),
    ("brainpoolp512r1", 0),
    ("brainpoolp256r1tls13", 0),
    ("brainpoolp384r1tls13", 0),
    ("brainpoolp512r1tls13", 0),
    ("ffdhe2048", 0),
    ("ffdhe3072", 0),
    ("ffdhe4096", 0),
    ("ffdhe6144", 0),
    ("ffdhe8192", 0),
    ("mlkem512", 0),
    ("mlkem768", 0),
    ("x25519mlkem768", 0),
    ("secp256r1mlkem768", 0),
];

/// The code points of `names`; `unknown` for a name OpenSSL does not have and
/// that no `?` allows to be.
fn known<'a>(
    names: impl Iterator<Item = &'a str>,
    table: &[(&str, u16)],
    option: &str,
    unknown: Refusal,
) -> Result<CodePoints, Refusal> {
    let mut found = Vec::new();
    let mut left_out = false;
    for name in names {
        let optional = name.contains('?');
        let name = name.trim_start_matches(['?', '*']).to_ascii_lowercase();
        match table.iter().find(|(it, _)| *it == name) {
            Some((_, 0)) => left_out = true,
            Some((_, code)) if !found.contains(code) => found.push(*code),
            Some(_) => {}
            None if optional => {}
            None => return Err(unknown),
        }
    }
    match found.is_empty() {
        false => Ok(found),
        true if left_out => Err((
            Some("ERR_FEATURE_UNAVAILABLE_ON_PLATFORM"),
            format!("Perry supports nothing of what \"options.{option}\" allows"),
        )),
        true => Err(unknown),
    }
}

pub(super) fn signatures(list: &str) -> Result<CodePoints, Refusal> {
    let unknown = (None, "error:00000000:lib(0)::reason(0)".to_owned());
    known(list.split(':'), &SIGNATURES, "sigalgs", unknown)
}

/// `None` for the default groups.
pub(super) fn groups(list: &str) -> Result<Option<CodePoints>, Refusal> {
    if matches!(list, "" | "auto" | "DEFAULT") {
        return Ok(None);
    }
    let unknown = (
        Some("ERR_CRYPTO_OPERATION_FAILED"),
        "Failed to set ECDH curve".to_owned(),
    );
    let names = list.split([':', '/']);
    known(names, &GROUPS, "ecdhCurve", unknown).map(Some)
}

/// The versions, a mask of `js_tls_effective_version_mask`, that these
/// `secureOptions` of OpenSSL forbid.
pub(super) fn forbidden_versions(secure_options: u32) -> i32 {
    const NO_TLSV1_2: u32 = 0x0800_0000;
    const NO_TLSV1_3: u32 = 0x2000_0000;
    i32::from(secure_options & NO_TLSV1_2 != 0) | i32::from(secure_options & NO_TLSV1_3 != 0) << 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn older(list: &str) -> CodePoints {
        ciphers(list).unwrap().tls12
    }

    fn code<T: std::fmt::Debug>(result: Result<T, Refusal>) -> Option<&'static str> {
        result.unwrap_err().0
    }

    #[test]
    fn a_cipher_string_is_read_as_openssl_does() {
        let all = [0xC02C, 0xC030, 0xCCA9, 0xCCA8, 0xC02B, 0xC02F];
        assert_eq!(older("ALL"), all);
        assert_eq!(older("DEFAULT@SECLEVEL=1"), all);
        assert_eq!(older("FOO:ECDHE-RSA-AES128-GCM-SHA256"), [0xC02F]);
        assert_eq!(older("ECDHE+AESGCM:!aECDSA"), [0xC030, 0xC02F]);
        assert_eq!(older("AES128,AES256;-ECDSA"), [0xC02F, 0xC030]);
        assert_eq!(
            older("ALL:+AESGCM"),
            [0xCCA9, 0xCCA8, 0xC02C, 0xC030, 0xC02B, 0xC02F]
        );
        assert_eq!(older("AES128:AES256:@STRENGTH")[..2], [0xC02C, 0xC030]);
        assert_eq!(older("FIPS"), [0xC02C, 0xC030, 0xC02B, 0xC02F]);
        assert_eq!(older("ALL:!FIPS"), [0xCCA9, 0xCCA8]);
        // A suite that `!` removed does not come back.
        assert_eq!(older("AES128:!aRSA:ALL").len(), 3);
        for none in [
            "NOT_A_CIPHER",
            "!ALL",
            "ecdhe-rsa-aes128-gcm-sha256",
            "RSA",
            "@STRENGTH",
        ] {
            assert_eq!(
                code(ciphers(none)),
                Some("ERR_SSL_NO_CIPHER_MATCH"),
                "{none}"
            );
        }
        assert_eq!(code(ciphers("ALL@FOO")), Some("ERR_SSL_INVALID_COMMAND"));
        assert_eq!(
            code(ciphers("ALL@SECLEVEL=9")),
            Some("ERR_SSL_INVALID_COMMAND")
        );
        assert_eq!(
            code(ciphers("ALL@SECLEVEL=3")),
            Some("ERR_FEATURE_UNAVAILABLE_ON_PLATFORM")
        );
        assert_eq!(code(ciphers(":")), Some("ERR_INVALID_ARG_VALUE"));
    }

    #[test]
    fn a_name_of_tls_1_3_goes_to_a_list_of_its_own() {
        let list = ciphers("TLS_AES_128_GCM_SHA256:TLS_AES_256_GCM_SHA384").unwrap();
        assert!(list.tls12.is_empty());
        assert_eq!(list.tls13, Some(vec![0x1301, 0x1302]));
        let list = ciphers("TLS_AES_128_GCM_SHA256:DHE-RSA-AES128-GCM-SHA256").unwrap();
        assert_eq!(list.all(), [0x1301]);
        assert_eq!(ciphers("ALL").unwrap().tls13, None);
        for none in ["TLS_FOO", "!TLS_AES_128_GCM_SHA256"] {
            assert_eq!(code(ciphers(none)), Some("ERR_SSL_NO_CIPHER_MATCH"));
        }
    }

    #[test]
    fn a_name_that_rustls_lacks_is_left_out_unless_it_is_the_only_one() {
        assert_eq!(
            signatures("RSA+SHA1:ed25519:RSA+SHA256"),
            Ok(vec![0x0807, 0x0401])
        );
        assert_eq!(signatures("?foo:PSS+sha256"), Ok(vec![0x0804]));
        assert_eq!(code(signatures("RSA+MD5:ed25519")), None);
        assert_eq!(groups("auto"), Ok(None));
        assert_eq!(groups("*P-384/P-521:X25519"), Ok(Some(vec![24, 29])));
        assert_eq!(
            code(groups("not-a-curve")),
            Some("ERR_CRYPTO_OPERATION_FAILED")
        );
        for alone in [code(signatures("ed448")), code(groups("P-521"))] {
            assert_eq!(alone, Some("ERR_FEATURE_UNAVAILABLE_ON_PLATFORM"));
        }
    }
}
