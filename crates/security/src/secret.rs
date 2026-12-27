use std::fmt;

use zeroize::Zeroizing;

const MAX_LENGTH: usize = 1024;

/// An API key. It cannot be printed, copied or serialized, and is erased from memory at the end.
/// The copies that the network library makes to send it are not erased.
pub struct Secret(Zeroizing<String>);

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("the key is empty, too long or has characters that a key cannot have")]
pub struct InvalidKey;

impl Secret {
    /// Accepts visible ASCII characters. Spaces and line breaks at the ends are removed.
    pub fn parse(text: String) -> Result<Self, InvalidKey> {
        let text = Zeroizing::new(text);
        let key = text.trim();
        let valid = (1..=MAX_LENGTH).contains(&key.len())
            && key.bytes().all(|byte| byte.is_ascii_graphic());
        if valid {
            Ok(Self(Zeroizing::new(key.into())))
        } else {
            Err(InvalidKey)
        }
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("***")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_never_printed() {
        #[derive(Debug)]
        #[allow(dead_code)]
        struct Holder {
            key: Secret,
        }
        let key = Secret::parse("INVENTED-KEY".into()).unwrap();
        assert_eq!(format!("{key:?}"), "***");
        let holder = format!("{:#?}", Holder { key });
        assert!(!holder.contains("INVENTED-KEY"), "{holder}");
    }

    #[test]
    fn the_ends_are_trimmed() {
        for text in ["INVENTED-KEY", " INVENTED-KEY\r\n", "\tINVENTED-KEY "] {
            assert_eq!(Secret::parse(text.into()).unwrap().expose(), "INVENTED-KEY");
        }
        let longest = "k".repeat(1024);
        assert_eq!(Secret::parse(longest.clone()).unwrap().expose(), longest);
    }

    #[test]
    fn odd_keys_are_refused() {
        let long = "k".repeat(1025);
        let refused = [
            "",
            " \n",
            "INVENTED KEY",
            "INVENTED\nKEY",
            "INVENTED\0KEY",
            "INVENTED\u{7f}KEY",
            "INVENTED\u{a0}KEY",
            "INVENTED\u{200b}KEY",
            "INVENTED-KEÝ",
            &long,
        ];
        for text in refused {
            let error = Secret::parse(text.into()).unwrap_err();
            assert!(!format!("{error} {error:?}").contains("INVENTED"));
        }
    }
}
