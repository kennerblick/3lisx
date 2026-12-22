use serde::Deserialize;

/// Settings for certificates that are obtained automatically (ADR-0011 to 0013).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Acme {
    /// URL of the directory of the certificate authority.
    pub directory: String,
    /// Must be set to true by a person, 3lisx never agrees on its own.
    pub terms_of_service_agreed: bool,
    /// Directory for accounts, keys and certificates.
    #[serde(default = "default_storage")]
    pub storage: String,
    /// PEM file with the roots that its certificates must lead to. Without it, those of the system.
    #[serde(default)]
    pub roots: Option<String>,
}

fn default_storage() -> String {
    "/var/lib/3lisx/acme".into()
}

impl Acme {
    /// Everything that belongs to one authority, so that a change from its test
    /// environment to production starts afresh.
    pub fn home(&self) -> String {
        let url = self.directory.trim_start_matches("https://");
        let mut name = String::new();
        for byte in url.bytes() {
            if byte.is_ascii_alphanumeric() || b"-.".contains(&byte) {
                name.push(char::from(byte));
            } else {
                name += &format!("_{byte:02x}");
            }
        }
        format!("{}/{name}", self.storage)
    }

    pub fn account_file(&self) -> String {
        format!("{}/account.json", self.home())
    }

    /// Key and certificate chain in one file, so that they always fit together.
    pub fn certificate_file(&self, name: &str) -> String {
        format!("{}/certificates/{name}.pem", self.home())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authorities_do_not_share_files() {
        let home = |directory: &str| {
            let acme = Acme {
                directory: directory.into(),
                terms_of_service_agreed: true,
                storage: "/s".into(),
                roots: None,
            };
            acme.home()
        };
        assert_eq!(home("https://ca.example/dir"), "/s/ca.example_2fdir");
        assert_ne!(
            home("https://ca.example/a/b"),
            home("https://ca.example/a_b")
        );
    }
}
