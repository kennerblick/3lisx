use elisx_config::Certificate;

use crate::output::new_name;

/// The authority that Traefik and Caddy use unless another one is named.
pub const USUAL_AUTHORITY: &str = "https://acme-v02.api.letsencrypt.org/directory";

pub const TERMS: &str = "3lisx obtains the certificate after you have agreed to the terms of the authority in the \
     result";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// The name of a certificate from files.
    Files(String),
    Automatic,
}

/// 3lisx only knows one authority, so the first one is used.
pub fn choose_authority(chosen: &mut Option<String>, authority: &str) -> Result<(), &'static str> {
    match chosen.get_or_insert_with(|| authority.into()) == authority {
        true => Ok(()),
        false => {
            Err("3lisx only uses one certificate authority, and another site has a different one")
        }
    }
}

/// The name of the certificate with these files. It is added if it does not exist yet.
pub fn certificate_for(
    known: &mut Vec<Certificate>,
    name: &str,
    chain: Option<String>,
    key: Option<String>,
) -> String {
    let is_same = |c: &&Certificate| !c.acme && c.chain == chain && c.key == key;
    if let Some(known) = known.iter().find(is_same) {
        return known.name.clone();
    }
    let name = new_name(name, known.iter().map(|c| c.name.as_str()));
    known.push(Certificate {
        name: name.clone(),
        chain,
        key,
        acme: false,
    });
    name
}

/// A new certificate that 3lisx obtains.
pub fn automatic(certificates: &mut Vec<Certificate>, host: &str) -> String {
    let name = new_name(host, certificates.iter().map(|c| c.name.as_str()));
    certificates.push(Certificate {
        name: name.clone(),
        chain: None,
        key: None,
        acme: true,
    });
    name
}
