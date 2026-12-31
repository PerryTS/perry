//! The flexible day period (CLDR `B`) an explicit `dayPeriod` option writes,
//! from the CLDR names and rule sets in the interval table (`intl-datetime`).
//! ICU4X has no flexible period names, so ICU's `SimpleDateFormat` rules are
//! applied here: a 24-hour clock drops the period, a 12-hour clock writes the
//! locale's `Bh`/`Bhm`/`Bhms` pattern.

/// The `dayPeriod` option a component format still writes: none beside an
/// hour on a 24-hour clock (de `{hour, dayPeriod}` is `00 Uhr`).
pub(super) fn effective<'a>(
    day_period: Option<&'a str>,
    has_hour: bool,
    hour_cycle: &str,
) -> Option<&'a str> {
    day_period.filter(|_| !(has_hour && matches!(hour_cycle, "h23" | "h24")))
}

#[cfg(feature = "intl-datetime")]
pub(super) use data::flexible_parts;
#[cfg(feature = "intl-datetime")]
pub(crate) use data::name;

#[cfg(not(feature = "intl-datetime"))]
pub(super) fn flexible_parts(
    _locale: &str,
    _time: (u32, u32, u32),
    _time_opts: [Option<&str>; 3],
    _day_period: Option<&str>,
    _hour_cycle: &str,
    _other_fields: bool,
) -> Option<Vec<(&'static str, String)>> {
    None
}

#[cfg(feature = "intl-datetime")]
mod data {
    use crate::intl::cldr::{self, INTERVALS};

    const RS: char = '\u{1e}';
    const US: char = '\u{1f}';

    /// The rule set ICU finds by truncating the locale (`zh-Hant-TW` reads `zh`).
    fn rule_set(locale: &str) -> Option<&'static str> {
        let mut tag = cldr::data_tag(locale);
        loop {
            if let Some(rules) = INTERVALS.get_exact("root", &format!("dayPeriodRules/{tag}")) {
                return Some(rules);
            }
            tag = tag.rsplit_once('-')?.0.to_string();
        }
    }

    fn period_of_hour(rules: &'static str, hour: u32) -> Option<&'static str> {
        rules.split(RS).find_map(|item| {
            let (name, span) = item.split_once(US)?;
            let (from, before) = span.split_once('-')?;
            let (from, before): (u32, u32) = (from.parse().ok()?, before.parse().ok()?);
            let inside = if from < before {
                (from..before).contains(&hour)
            } else {
                hour >= from || hour < before
            };
            inside.then_some(name)
        })
    }

    /// Noon at 12:00:00 where the rule set has it, else the hour's period;
    /// midnight is never written. Without a rule set or a name, am/pm.
    pub(crate) fn name(
        locale: &str,
        option: &str,
        (hour, minute, second): (u32, u32, u32),
    ) -> Option<String> {
        let width = match option {
            "long" => "wide",
            "narrow" => "narrow",
            _ => "abbreviated",
        };
        let chain = cldr::chain(locale);
        let lookup = |period: &str| INTERVALS.get(&chain, &format!("dayPeriod/{width}/{period}"));
        if let Some(rules) = rule_set(locale) {
            let noon = (hour, minute, second) == (12, 0, 0)
                && rules.split(RS).any(|item| item.starts_with("noon\u{1f}"));
            let found = noon
                .then(|| lookup("noon"))
                .flatten()
                .or_else(|| period_of_hour(rules, hour).and_then(lookup));
            if let Some(found) = found {
                return Some(found.to_string());
            }
        }
        crate::intl::icu_dtf::am_pm_name(locale, hour as u8, minute as u8)
    }

    /// `dayPeriod` alone, or with time fields on a 12-hour clock. `None` keeps
    /// the caller's formatter (no `dayPeriod`, `other_fields`, a 24-hour clock).
    pub(in crate::intl::date_collator) fn flexible_parts(
        locale: &str,
        (hour, minute, second): (u32, u32, u32),
        [hour_opt, minute_opt, second_opt]: [Option<&str>; 3],
        day_period: Option<&str>,
        hour_cycle: &str,
        other_fields: bool,
    ) -> Option<Vec<(&'static str, String)>> {
        let option = day_period.filter(|_| !other_fields)?;
        let Some(hour_style) = hour_opt else {
            return (minute_opt.is_none() && second_opt.is_none())
                .then(|| name(locale, option, (hour, 0, 0)).map(|n| vec![("dayPeriod", n)]))
                .flatten();
        };
        if !matches!(hour_cycle, "h11" | "h12") {
            return None;
        }
        let (has_second, has_minute) = (
            second_opt.is_some(),
            minute_opt.is_some() || second_opt.is_some(),
        );
        let skeleton = match (has_minute, has_second) {
            (_, true) => "Bhms",
            (true, false) => "Bhm",
            _ => "Bh",
        };
        let pattern = INTERVALS.get(&cldr::chain(locale), &format!("available/{skeleton}"))?;
        let shown = (
            hour,
            if has_minute { minute } else { 0 },
            if has_second { second } else { 0 },
        );
        let period = name(locale, option, shown)?;
        let system = crate::intl::numbering_system::numbering_system_from_locale(locale)
            .unwrap_or_else(|| crate::intl::numbering_system::default_numbering_system(locale));
        let digits = crate::intl::number_format_digits::numbering_system_digits(&system);
        let number = |value: u32, width: usize| {
            let text = format!("{value:0width$}");
            match digits {
                Some(table) => text
                    .chars()
                    .map(|c| table[(c as u8 - b'0') as usize])
                    .collect(),
                None => text,
            }
        };
        let mut parts = Vec::new();
        let mut literal = String::new();
        let mut chars = pattern.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\'' {
                if chars.peek() == Some(&'\'') {
                    chars.next();
                    literal.push('\'');
                    continue;
                }
                for quoted in chars.by_ref() {
                    if quoted == '\'' {
                        break;
                    }
                    literal.push(quoted);
                }
                continue;
            }
            if !ch.is_ascii_alphabetic() {
                literal.push(ch);
                continue;
            }
            let mut width = 1;
            while chars.peek() == Some(&ch) {
                chars.next();
                width += 1;
            }
            let part = match ch {
                'h' | 'K' | 'H' | 'k' => {
                    let width = if hour_style == "2-digit" { 2 } else { width };
                    (
                        "hour",
                        number(super::super::cycle_hour(hour, hour_cycle), width),
                    )
                }
                'm' => ("minute", number(minute, 2)),
                's' => ("second", number(second, 2)),
                'B' => ("dayPeriod", period.clone()),
                _ => return None,
            };
            if !literal.is_empty() {
                parts.push(("literal", std::mem::take(&mut literal)));
            }
            parts.push(part);
        }
        if !literal.is_empty() {
            parts.push(("literal", literal));
        }
        Some(parts)
    }
}

#[cfg(all(test, feature = "intl-datetime"))]
mod tests {
    use super::super::locale_time_tests::{check, format_and_parts};

    /// What Node 26.12.1 prints for `dayPeriod` with each width, alone and with
    /// an hour, at 2024-01-15 00:00, 06:00, 12:00, 15:00 and 21:00 UTC.
    #[test]
    fn day_period_names_follow_the_locale() {
        const AT: [f64; 5] = [
            1705276800000.0,
            1705298400000.0,
            1705320000000.0,
            1705330800000.0,
            1705352400000.0,
        ];
        let rows: &[(&str, &str, [&str; 5])] = &[
            (
                "fr-FR",
                r#"{"dayPeriod":"short","timeZone":"UTC"}"#,
                ["matin", "matin", "midi", "après-midi", "soir"],
            ),
            (
                "fr-FR",
                r#"{"dayPeriod":"long","timeZone":"UTC"}"#,
                ["du matin", "du matin", "midi", "de l’après-midi", "du soir"],
            ),
            (
                "fr-FR",
                r#"{"dayPeriod":"narrow","timeZone":"UTC"}"#,
                ["matin", "mat.", "midi", "ap.m.", "soir"],
            ),
            (
                "de-DE",
                r#"{"dayPeriod":"short","timeZone":"UTC"}"#,
                ["nachts", "morgens", "mittags", "nachm.", "abends"],
            ),
            (
                "de-DE",
                r#"{"dayPeriod":"long","timeZone":"UTC"}"#,
                ["nachts", "morgens", "mittags", "nachmittags", "abends"],
            ),
            (
                "ja-JP",
                r#"{"dayPeriod":"short","timeZone":"UTC"}"#,
                ["夜中", "朝", "正午", "昼", "夜"],
            ),
            (
                "en-US",
                r#"{"dayPeriod":"narrow","timeZone":"UTC"}"#,
                [
                    "in the morning",
                    "in the morning",
                    "n",
                    "in the afternoon",
                    "at night",
                ],
            ),
            (
                "de-DE",
                r#"{"hour":"numeric","dayPeriod":"short","timeZone":"UTC"}"#,
                ["00 Uhr", "06 Uhr", "12 Uhr", "15 Uhr", "21 Uhr"],
            ),
            (
                "en-GB",
                r#"{"hour":"numeric","minute":"2-digit","dayPeriod":"long","timeZone":"UTC"}"#,
                ["0:00", "6:00", "12:00", "15:00", "21:00"],
            ),
            (
                "en-US",
                r#"{"hour":"numeric","dayPeriod":"narrow","timeZone":"UTC"}"#,
                [
                    "12 in the morning",
                    "6 in the morning",
                    "12 n",
                    "3 in the afternoon",
                    "9 at night",
                ],
            ),
            (
                "zh-TW",
                r#"{"hour":"numeric","dayPeriod":"short","timeZone":"UTC"}"#,
                ["凌晨12時", "清晨6時", "中午12時", "下午3時", "晚上9時"],
            ),
            (
                "ko-KR",
                r#"{"hour":"numeric","minute":"2-digit","dayPeriod":"long","timeZone":"UTC"}"#,
                [
                    "밤 12:00",
                    "오전 6:00",
                    "정오 12:00",
                    "오후 3:00",
                    "밤 9:00",
                ],
            ),
            (
                "de-DE",
                r#"{"hour":"numeric","hour12":true,"dayPeriod":"short","timeZone":"UTC"}"#,
                [
                    "12 Uhr nachts",
                    "6 Uhr morgens",
                    "12 Uhr mittags",
                    "3 Uhr nachm.",
                    "9 Uhr abends",
                ],
            ),
            (
                "ja-JP",
                r#"{"hour":"numeric","hour12":true,"dayPeriod":"short","timeZone":"UTC"}"#,
                ["夜中0時", "朝6時", "正午0時", "昼3時", "夜9時"],
            ),
            (
                "ru-RU",
                r#"{"hour":"numeric","hour12":true,"dayPeriod":"short","timeZone":"UTC"}"#,
                ["12 ночи", "6 утра", "12 полд.", "3 дня", "9 вечера"],
            ),
            (
                "ar-EG",
                r#"{"hour":"numeric","dayPeriod":"narrow","timeZone":"UTC"}"#,
                [
                    "١٢ منتصف الليل",
                    "٦ صباحًا",
                    "١٢ ظهرًا",
                    "٣ بعد الظهر",
                    "٩ مساءً",
                ],
            ),
        ];
        let mut failures = Vec::new();
        for &(locale, options, texts) in rows {
            for (&ms, text) in AT.iter().zip(texts) {
                let got = format_and_parts(locale, options, ms).0;
                if got != text {
                    failures.push(format!(
                        "{locale} {options} @{ms}: node {text:?}, perry {got:?}"
                    ));
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    /// The typed parts of a 12-hour flexible period pattern.
    #[test]
    fn day_period_parts_follow_the_pattern() {
        check(&[
            (
                "zh-TW",
                r#"{"hour":"numeric","minute":"2-digit","dayPeriod":"long","timeZone":"UTC"}"#,
                1705330800000.0,
                "下午3:00",
                "dayPeriod=下午;hour=3;literal=:;minute=00",
            ),
            (
                "en-US",
                r#"{"hour":"numeric","minute":"2-digit","second":"2-digit","dayPeriod":"short","timeZone":"UTC"}"#,
                1705330800000.0,
                "3:00:00 in the afternoon",
                "hour=3;literal=:;minute=00;literal=:;second=00;literal= ;dayPeriod=in the afternoon",
            ),
        ]);
    }
}
