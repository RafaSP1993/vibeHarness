use std::fmt;

// Limits of DNS.
const MAX_NAME: usize = 253;
const MAX_LABEL: usize = 63;

/// A domain name in its only accepted form: lowercase ASCII, at least two labels, no port.
/// It is compared whole: `example.com` does not include `api.example.com`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Host(String);

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a valid domain name")]
pub struct InvalidHost;

impl Host {
    pub fn parse(text: &str) -> Result<Self, InvalidHost> {
        // `url` decodes `%`, so refuse it: what the user reads must be what is compared.
        if text.contains('%') {
            return Err(InvalidHost);
        }
        let Ok(url::Host::Domain(name)) = url::Host::parse(text) else {
            return Err(InvalidHost);
        };
        let name = name.strip_suffix('.').unwrap_or(&name);
        let valid = name.len() <= MAX_NAME && name.contains('.') && name.split('.').all(is_label);
        valid.then(|| Self(name.into())).ok_or(InvalidHost)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Host {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

fn is_label(label: &str) -> bool {
    let allowed =
        |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-_".contains(&byte);
    (1..=MAX_LABEL).contains(&label.len()) && label.bytes().all(allowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_is_normalized() {
        let cases = [
            ("example.com", "example.com"),
            ("Example.COM.", "example.com"),
            ("mañana.es", "xn--maana-pta.es"),
            ("api-1.example.com", "api-1.example.com"),
        ];
        for (text, expected) in cases {
            assert_eq!(Host::parse(text).unwrap().to_string(), expected);
        }
    }

    #[test]
    fn other_texts_are_refused() {
        let long_label = format!("{}.com", "a".repeat(64));
        let long_name = format!("{}com", "abcdefg.".repeat(32));
        let refused = [
            "",
            ".",
            "1.2.3.4",
            "0x7f.1",
            "[::1]",
            "2130706433",
            "a b",
            "a b.com",
            " example.com",
            "*.example.com",
            "example.com:8080",
            "user@example.com",
            "https://example.com",
            "example.com/path",
            "example%2ecom",
            "example..com",
            ".example.com",
            "example.com..",
            "localhost",
            "printer",
            &long_label,
            &long_name,
        ];
        for text in refused {
            assert_eq!(Host::parse(text), Err(InvalidHost), "{text}");
        }
    }
}
