//! The PHC text of a digest: `$id[$v=N][$name=value,…][$salt[$hash]]`, read
//! and refused as `@phc/format` does it for the npm package.

use crate::{ALGORITHMS, Costs, Fault, Job};
use perry_codec::base64::{Engine, engine::general_purpose::STANDARD_NO_PAD as BASE64};

pub(crate) struct Digest {
    pub id: String,
    pub version: Option<f64>,
    pub salt: Option<Vec<u8>>,
    pub hash: Option<Vec<u8>>,
    pub data: Vec<u8>,
    costs: Option<(f64, f64, f64)>,
}

fn is_name(text: &str) -> bool {
    (1..=32).contains(&text.len())
        && text
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'))
}

fn is_value(text: &str) -> bool {
    text.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'+' | b'.' | b'-'))
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// `Buffer.from(text, "base64")`: other characters are skipped and a rest of
/// less than a byte is dropped. A bcrypt digest, which has a `.`, is read too.
fn decode(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len() * 3 / 4);
    let (mut rest, mut bits) = (0_u32, 0);
    for symbol in text.bytes() {
        let value = match symbol {
            b'A'..=b'Z' => symbol - b'A',
            b'a'..=b'z' => symbol - b'a' + 26,
            b'0'..=b'9' => symbol - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        };
        rest = rest << 6 | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((rest >> bits) as u8);
        }
    }
    bytes
}

impl Digest {
    pub(crate) fn parse(text: &str) -> Result<Self, Fault> {
        if text.is_empty() {
            return Err(Fault::type_error("pchstr must be a non-empty string"));
        }
        let Some(fields) = text.strip_prefix('$') else {
            return Err(Fault::type_error("pchstr must contain a $ as first char"));
        };
        let mut fields: Vec<&str> = fields.split('$').collect();
        let version = fields
            .get(1)
            .and_then(|field| field.strip_prefix("v="))
            .filter(|digits| is_digits(digits));
        let most = if version.is_some() { 5 } else { 4 };
        if fields.len() > most {
            return Err(Fault::type_error(format!(
                "pchstr contains too many fileds: {}/{most}",
                fields.len()
            )));
        }
        let id = fields.remove(0);
        if !is_name(id) {
            return Err(Fault::type_error("id must satisfy /^[a-z0-9-]{1,32}$/"));
        }
        if version.is_some() {
            fields.remove(0);
        }
        let mut last = None;
        let mut before = None;
        if fields.last().is_some_and(|field| is_value(field)) {
            last = fields.pop();
            if fields.last().is_some_and(|field| is_value(field)) {
                before = fields.pop();
            }
        }
        // One field alone is the salt.
        let (salt, hash) = if before.is_some() {
            (before, last)
        } else {
            (last, None)
        };
        let mut digest = Self {
            id: id.to_owned(),
            // As in the original, version 0 is no version.
            version: version
                .and_then(|digits| digits.parse().ok())
                .filter(|&number| number != 0.0),
            salt: salt.map(decode),
            hash: hash.map(decode),
            data: Vec::new(),
            costs: None,
        };
        if let Some(params) = fields.pop() {
            digest.read_params(params)?;
        }
        if !fields.is_empty() {
            return Err(Fault::type_error(format!(
                "pchstr contains unrecognized fileds: {}",
                fields.join(",")
            )));
        }
        Ok(digest)
    }

    fn read_params(&mut self, params: &str) -> Result<(), Fault> {
        // What is missing or no number counts as 0, which the derivation refuses.
        let (mut memory, mut time, mut lanes) = (0.0, 0.0, 0.0);
        for param in params.split(',') {
            let Some((name, value)) = param.split_once('=') else {
                return Err(Fault::type_error("params must be in the format name=value"));
            };
            if !is_name(name) {
                return Err(Fault::type_error(
                    "params names must satisfy /^[a-z0-9-]{1,32}$/",
                ));
            }
            if value.is_empty() || !is_value(value) {
                return Err(Fault::type_error(
                    "params values must satisfy /^[a-zA-Z0-9/+.-]+$/",
                ));
            }
            let number = || {
                if is_digits(value) {
                    value.parse().unwrap_or(0.0)
                } else {
                    0.0
                }
            };
            match name {
                "m" => memory = number(),
                "t" => time = number(),
                "p" => lanes = number(),
                "data" => self.data = decode(value),
                _ => {}
            }
        }
        self.costs = Some((memory, time, lanes));
        Ok(())
    }

    /// `m`, `t` and `p`.
    pub(crate) fn costs(&self) -> Result<(f64, f64, f64), Fault> {
        self.costs
            .ok_or_else(|| Fault::type_error("digest has no m, t and p"))
    }
}

pub(crate) fn format(job: &Job, hash: Vec<u8>) -> String {
    let id = ALGORITHMS
        .iter()
        .find(|entry| entry.0 == job.algorithm)
        .map_or("", |entry| entry.1);
    let Costs {
        memory,
        time,
        lanes,
        version,
    } = job.costs;
    let data = if job.data.is_empty() {
        String::new()
    } else {
        format!(",data={}", BASE64.encode(&job.data))
    };
    format!(
        "${id}$v={version}$m={memory},t={time},p={lanes}{data}${}${}",
        BASE64.encode(&job.salt),
        BASE64.encode(hash)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(text: &str) -> String {
        Digest::parse(text)
            .err()
            .expect("the digest must be refused")
            .message
    }

    #[test]
    fn reads_every_field() {
        let digest = Digest::parse("$argon2id$v=19$m=8,t=1,p=2,data=AQI$c2FsdHNhbHQ$aGFzaA").ok();
        let digest = digest.expect("a whole digest");
        assert_eq!(digest.id, "argon2id");
        assert_eq!(digest.version, Some(19.0));
        assert_eq!(digest.costs, Some((8.0, 1.0, 2.0)));
        assert_eq!(digest.data, [1, 2]);
        assert_eq!(digest.salt.as_deref(), Some(&b"saltsalt"[..]));
        assert_eq!(digest.hash.as_deref(), Some(&b"hash"[..]));
    }

    #[test]
    fn decodes_as_a_node_buffer_does() {
        assert_eq!(decode("aGFzaA"), b"hash");
        assert_eq!(decode("aG.FzaA"), b"hash");
        assert_eq!(decode("-_8"), [0xfb, 0xff]);
        assert_eq!(decode("aGFza"), b"has");
    }

    #[test]
    fn refuses_what_the_original_refuses() {
        assert_eq!(
            message("$argon2id$v=19$m=8,t=1,p=1$x=1$c2FsdA$aGFzaA"),
            "pchstr contains too many fileds: 6/5"
        );
        assert_eq!(
            message("$argon2id$m=8$x=1$c2FsdA"),
            "pchstr contains unrecognized fileds: m=8"
        );
        assert_eq!(
            message("$argon2id$=1$c2FsdA$aGFzaA"),
            "params names must satisfy /^[a-z0-9-]{1,32}$/"
        );
        let bcrypt = Digest::parse("$2b$10$N9qo8uLOickgx2ZMRZoMyeIjZAgcfl7p92ldGxad68LJZdL17lhWy")
            .ok()
            .expect("a PHC text");
        assert!(bcrypt.costs().is_err());
    }
}
