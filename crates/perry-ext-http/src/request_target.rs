//! Where a client request goes, before its port is settled: a port that is
//! named and one that is absent differ here, and no longer do in a URL string.

use crate::ClientRequestHandle;
use serde_json::Value;

pub(crate) struct Target {
    pub(crate) scheme: String,
    /// An IPv6 address has no brackets here.
    pub(crate) host: String,
    /// The port the request names. A URL that writes its scheme's own port
    /// names none, as in `new URL()`; `options.port` names any but a falsy one.
    pub(crate) port: Option<String>,
    pub(crate) path: String,
    /// `options.path` where it is no path of the host: the authority a CONNECT
    /// names, the URL a proxy is asked for, `*`. It is sent as written.
    pub(crate) written: Option<String>,
    /// Whether a URL or `options.protocol` chose the scheme.
    pub(crate) names_protocol: bool,
}

impl Target {
    /// The URL argument and the options bag, whose fields win, as in Node.
    pub(crate) fn new(url: Option<&str>, options: &Value, module: &str) -> Self {
        let url = url.and_then(|raw| url::Url::parse(raw).ok());
        let text = |name: &str| options.get(name).and_then(Value::as_str);
        let protocol = text("protocol").filter(|protocol| !protocol.is_empty());
        let names_protocol = protocol.is_some() || url.is_some();
        let scheme = protocol
            .map(|protocol| protocol.trim_end_matches(':'))
            .or(url.as_ref().map(url::Url::scheme))
            .unwrap_or(module)
            .to_string();
        let host = text("hostname")
            .or_else(|| text("host"))
            .map(host_of_option)
            .or(url.as_ref().and_then(bare_host))
            .unwrap_or("localhost")
            .to_string();
        let port = match options.get("port") {
            Some(port) => named_port(port),
            None => url
                .as_ref()
                .and_then(url::Url::port)
                .map(|port| port.to_string()),
        };
        let (written, path) = match text("path") {
            Some(path) if !path.is_empty() && !path.starts_with('/') => (Some(path), Some("/")),
            path => (None, path),
        };
        let path = path.map_or_else(
            || {
                url.as_ref().map_or("/", |url| {
                    &url[url::Position::BeforePath..url::Position::AfterQuery]
                })
            },
            |path| path,
        );
        Self {
            path: path.to_string(),
            written: written.map(String::from),
            scheme,
            host,
            port,
            names_protocol,
        }
    }

    pub(crate) fn url(&self, port: Option<&str>) -> String {
        let Self { scheme, path, .. } = self;
        let host = self.authority();
        match port {
            Some(port) => format!("{scheme}://{host}:{port}{path}"),
            None => format!("{scheme}://{host}{path}"),
        }
    }

    /// The host as a URL and the `Host` header write it.
    pub(crate) fn authority(&self) -> String {
        match self.host.contains(':') {
            true => format!("[{}]", self.host),
            false => self.host.clone(),
        }
    }
}

/// `options.host`: an IPv6 address, or a name that may carry a port, which is
/// dropped.
fn host_of_option(host: &str) -> &str {
    let address = host.trim_start_matches('[').trim_end_matches(']');
    if address.parse::<std::net::Ipv6Addr>().is_ok() {
        return address;
    }
    host.split(':').next().unwrap_or(host)
}

/// The host of `url`, an IPv6 address without its brackets, as `req.host`.
pub(crate) fn bare_host(url: &url::Url) -> Option<&str> {
    let host = url.host_str()?;
    Some(host.trim_start_matches('[').trim_end_matches(']'))
}

/// `req.path`: the request-target.
pub(crate) fn path(request: &ClientRequestHandle) -> String {
    if let Some(written) = &request.surface.written_target {
        return written.clone();
    }
    let path = |url: &url::Url| match &url[url::Position::BeforePath..url::Position::AfterQuery] {
        "" => "/".to_string(),
        path => path.to_string(),
    };
    match &request.surface.parsed_url {
        Some(url) if url.as_str() == request.url => path(url),
        _ => url::Url::parse(&request.url).map_or(String::new(), |url| path(&url)),
    }
}

fn named_port(port: &Value) -> Option<String> {
    port.as_str()
        .map(String::from)
        .or_else(|| port.as_f64().map(|port| (port as u64).to_string()))
        .filter(|text| !text.is_empty() && port.as_f64() != Some(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn port(url: Option<&str>, options: Value) -> Option<String> {
        Target::new(url, &options, "http").port
    }

    #[test]
    fn a_named_port_differs_from_an_absent_one() {
        assert_eq!(port(None, json!({"port": 80})).as_deref(), Some("80"));
        assert_eq!(port(None, json!({"port": "80"})).as_deref(), Some("80"));
        for options in [json!({}), json!({"port": 0}), json!({"port": ""})] {
            assert_eq!(port(None, options), None);
        }
        assert_eq!(port(Some("http://h:80/"), json!({})), None);
        assert_eq!(
            port(Some("https://h:80/"), json!({})).as_deref(),
            Some("80")
        );
        let both = port(Some("http://h:7/"), json!({"port": 80}));
        assert_eq!(both.as_deref(), Some("80"));
    }

    #[test]
    fn a_target_that_is_no_path_stays_out_of_the_url() {
        for written in ["a.test:443", "*", "http://other.test/a?b"] {
            let target = Target::new(None, &json!({"port": 8080, "path": written}), "http");
            assert_eq!(target.written.as_deref(), Some(written));
            assert_eq!(target.url(Some("8080")), "http://localhost:8080/");
        }
        for path in ["/", "/a?b", ""] {
            let target = Target::new(None, &json!({ "path": path }), "http");
            assert_eq!(target.written, None);
            assert_eq!(target.url(None), format!("http://localhost{path}"));
        }
    }

    #[test]
    fn an_ipv6_host_has_brackets_only_in_the_url() {
        let ipv6 = [
            (None, json!({"host": "::1"})),
            (None, json!({"hostname": "::1"})),
            (Some("http://[::1]/"), json!({})),
        ];
        for (url, options) in ipv6 {
            let target = Target::new(url, &options, "http");
            assert_eq!(target.host, "::1");
            assert_eq!(target.url(Some("8080")), "http://[::1]:8080/");
        }
        let target = Target::new(None, &json!({"host": "a.test:99"}), "http");
        assert_eq!(target.url(None), "http://a.test/");
    }

    #[test]
    fn options_win_over_the_url() {
        let target = Target::new(
            Some("http://h:7/a?b#c"),
            &json!({"hostname": "other", "protocol": "https:"}),
            "http",
        );
        assert_eq!(target.url(target.port.as_deref()), "https://other:7/a?b");
        let target = Target::new(None, &json!({"port": 8080, "path": "/v1"}), "https");
        assert_eq!(target.url(Some("8080")), "https://localhost:8080/v1");
        assert!(!target.names_protocol);
    }
}
