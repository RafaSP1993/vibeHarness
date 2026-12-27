use std::net::IpAddr;

use domain::Host;
use url::Url;

/// Why an address is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Blocked {
    #[error("the address is not valid")]
    Invalid,
    #[error("only https is allowed")]
    NotHttps,
    #[error("the address holds a user or a password")]
    HasUser,
    #[error("only the usual port is allowed")]
    Port,
    #[error("the address does not have a domain name")]
    Host,
    #[error("the domain is not the approved one")]
    NotApproved,
    #[error("the domain leads to an internal address")]
    InternalAddress,
}

/// Accepts only `https://name/...`, on port 443 and without a user.
/// The returned address uses the same spelling of the name as `Host`.
pub fn check_url(url: &str) -> Result<(Url, Host), Blocked> {
    let mut url = Url::parse(url).map_err(|_| Blocked::Invalid)?;
    if url.scheme() != "https" {
        return Err(Blocked::NotHttps);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Blocked::HasUser);
    }
    if url.port().is_some() {
        return Err(Blocked::Port);
    }
    let host = Host::parse(url.host_str().unwrap_or_default()).map_err(|_| Blocked::Host)?;
    url.set_host(Some(host.as_str()))
        .map_err(|_| Blocked::Host)?;
    Ok((url, host))
}

/// Says if an IP is reachable by anyone on the internet, so not of this computer or its network.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let ip = ip.to_bits();
            !SPECIAL_V4.iter().any(|(range, prefix)| {
                let shift = 32 - prefix;
                ip >> shift == u32::from_be_bytes(*range) >> shift
            })
        }
        IpAddr::V6(ip) => {
            let within = |range: u128, prefix: u32| (ip.to_bits() ^ range) >> (128 - prefix) == 0;
            // Only this block is in public use.
            within(0x2000 << 112, 3)
                && !SPECIAL_V6
                    .iter()
                    .any(|&(range, prefix)| within(range, prefix))
        }
    }
}

/// From the IANA registry of special addresses.
const SPECIAL_V4: [([u8; 4], u32); 15] = [
    ([0, 0, 0, 0], 8),       // this network
    ([10, 0, 0, 0], 8),      // private
    ([100, 64, 0, 0], 10),   // shared
    ([127, 0, 0, 0], 8),     // loopback
    ([169, 254, 0, 0], 16),  // link-local
    ([172, 16, 0, 0], 12),   // private
    ([192, 0, 0, 0], 24),    // protocols
    ([192, 0, 2, 0], 24),    // documentation
    ([192, 88, 99, 0], 24),  // 6to4
    ([192, 168, 0, 0], 16),  // private
    ([198, 18, 0, 0], 15),   // benchmark
    ([198, 51, 100, 0], 24), // documentation
    ([203, 0, 113, 0], 24),  // documentation
    ([224, 0, 0, 0], 4),     // multicast
    ([240, 0, 0, 0], 4),     // reserved
];

const SPECIAL_V6: [(u128, u32); 4] = [
    (0x2001 << 112, 23),     // protocols, Teredo
    (0x2001_0db8 << 96, 32), // documentation
    (0x2002 << 112, 16),     // 6to4
    (0x3fff << 112, 20),     // documentation
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn internal_addresses_are_refused() {
        let refused = [
            "0.0.0.0",
            "0.1.2.3",
            "10.0.0.1",
            "10.255.255.255",
            "100.64.0.1",
            "100.127.255.255",
            "127.0.0.1",
            "127.255.255.255",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.255",
            "192.0.0.1",
            "192.0.2.1",
            "192.88.99.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.19.255.255",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "239.255.255.255",
            "240.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::127.0.0.1",
            "::ffff:127.0.0.1",
            "::ffff:1.1.1.1",
            "64:ff9b::7f00:1",
            "64:ff9b:1::1",
            "100::1",
            "2001::1",
            "2001:2::1",
            "2001:20::1",
            "2001:db8::1",
            "2002:7f00:1::1",
            "3fff::1",
            "3fff:fff:ffff::1",
            "5f00::1",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "fec0::1",
            "ff02::1",
        ];
        for ip in refused {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        let allowed = [
            "1.1.1.1",
            "9.255.255.255",
            "11.0.0.0",
            "100.63.255.255",
            "100.128.0.0",
            "172.15.255.255",
            "172.32.0.0",
            "192.0.1.1",
            "198.17.255.255",
            "198.20.0.0",
            "223.255.255.255",
            "2001:200::1",
            "2003::1",
            "2606:4700:4700::1111",
            "3ffe::1",
        ];
        for ip in allowed {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn disguised_addresses_are_refused() {
        let cases = [
            ("https://2130706433/", Blocked::Host),
            ("https://0x7f.1/", Blocked::Host),
            ("https://127.1/", Blocked::Host),
            ("https://1.1.1.1/", Blocked::Host),
            ("https://[::1]/", Blocked::Host),
            ("https://localhost/", Blocked::Host),
            ("https://*.example.com/", Blocked::Host),
            ("http://example.com/", Blocked::NotHttps),
            ("http://127.0.0.1/", Blocked::NotHttps),
            ("file:///c:/x", Blocked::NotHttps),
            ("data:text/html,x", Blocked::NotHttps),
            ("https://a@example.com/", Blocked::HasUser),
            ("https://:b@example.com/", Blocked::HasUser),
            ("https://example.com:8443/", Blocked::Port),
            ("https://example.com:80/", Blocked::Port),
            ("https://", Blocked::Invalid),
            ("example.com", Blocked::Invalid),
            ("", Blocked::Invalid),
        ];
        for (url, expected) in cases {
            assert_eq!(check_url(url), Err(expected), "{url}");
        }
    }

    #[test]
    fn valid_addresses_are_normalized() {
        for text in [
            "https://example.com/a?b=c",
            "https://EXAMPLE.com.:443/a?b=c",
            "HTTPS:\\\\example.com\\a?b=c",
        ] {
            let (url, host) = check_url(text).unwrap();
            assert_eq!(url.as_str(), "https://example.com/a?b=c");
            assert_eq!(host.as_str(), "example.com");
        }
    }
}
