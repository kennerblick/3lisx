use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Important,
    Recommended,
}

/// Something that can be wrong with a site. The GUI translates the texts by `id`.
#[derive(Debug, PartialEq, Serialize)]
pub struct Rule {
    pub id: &'static str,
    pub severity: Severity,
    pub summary: &'static str,
    pub advice: &'static str,
}

pub const UNENCRYPTED: Rule = Rule {
    id: "unencrypted",
    severity: Severity::Important,
    summary: "Content is served without encryption.",
    advice: "Redirect all paths of the site over HTTP to https://{host}{uri}.",
};

pub const OLD_CLIENTS: Rule = Rule {
    id: "old-clients",
    severity: Severity::Recommended,
    summary: "The encryption is weaker than necessary to support old clients.",
    advice: "Use the TLS profile modern unless visitors depend on old devices.",
};

pub const NO_REQUEST_LIMIT: Rule = Rule {
    id: "no-request-limit",
    severity: Severity::Recommended,
    summary: "A single client can send any number of requests to the backend.",
    advice: "Set a limit for the site, unless it is only reached through another proxy.",
};

pub const UNREACHABLE: Rule = Rule {
    id: "unreachable",
    severity: Severity::Important,
    summary: "The site cannot be reached by its name.",
    advice: "Check the DNS entry, the firewall and the forwarding of the port. Some networks \
             only refuse connections that come from inside.",
};

pub const TLS_FAILED: Rule = Rule {
    id: "tls-failed",
    severity: Severity::Important,
    summary: "A secure connection is not possible.",
    advice: "Check that the certificate is valid, complete and from an authority that \
             browsers trust, and that the name leads to this server.",
};

pub const FAILING: Rule = Rule {
    id: "failing",
    severity: Severity::Important,
    summary: "The start page cannot be delivered.",
    advice: "Look into the log of 3lisx and of the backend.",
};

pub const NO_REDIRECT: Rule = Rule {
    id: "no-redirect",
    severity: Severity::Important,
    summary: "The unencrypted address does not lead to the encrypted one.",
    advice: "The configuration contains a redirect, so another server probably answers. \
             Check the DNS entry and the forwarding of the port.",
};

pub const NO_HSTS: Rule = Rule {
    id: "no-hsts",
    severity: Severity::Recommended,
    summary: "Browsers may still open the site without encryption.",
    advice: "Send the header Strict-Transport-Security, first with a short max-age.",
};

pub const TYPE_GUESSING: Rule = Rule {
    id: "type-guessing",
    severity: Severity::Recommended,
    summary: "Browsers may run a file as something else than it is.",
    advice: "Send the header X-Content-Type-Options with the value nosniff.",
};

pub const EMBEDDING: Rule = Rule {
    id: "embedding",
    severity: Severity::Recommended,
    summary: "Other sites can embed this one and trick visitors into clicking on it.",
    advice: "Send the header X-Frame-Options with the value DENY or SAMEORIGIN.",
};

pub const VERSION_SHOWN: Rule = Rule {
    id: "version-shown",
    severity: Severity::Recommended,
    summary: "The answer names the version of the software of the backend.",
    advice: "Remove the header by giving it an empty value.",
};

pub const INSECURE_COOKIE: Rule = Rule {
    id: "insecure-cookie",
    severity: Severity::Important,
    summary: "Browsers may send a cookie without encryption.",
    advice: "Let the backend set the cookie with the attribute Secure.",
};

#[cfg(test)]
mod tests {
    #[test]
    fn gui_translates_every_rule() {
        let texts = include_str!("../../../web/src/texts.ts");
        let lines = include_str!("rules.rs").lines();
        let ids: Vec<_> = lines
            .filter_map(|line| line.trim().strip_prefix("id: \"")?.strip_suffix("\","))
            .collect();
        assert!(ids.len() > 10, "{ids:?}");
        for id in ids {
            let translated = [format!("    \"{id}\": {{"), format!("    {id}: {{")];
            assert!(translated.iter().any(|entry| texts.contains(entry)), "{id}");
        }
    }
}
