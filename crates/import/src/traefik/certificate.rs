use super::{Context, Refusal, known::refuse_unknown, tree::Node};
use crate::{Level::Differs, output::certificate_for};

/// What Traefik uses unless another authority is named.
const USUAL_AUTHORITY: &str = "https://acme-v02.api.letsencrypt.org/directory";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// The name of a certificate from files.
    Files(String),
    Automatic,
}

/// Makes sure that nobody needs a certificate to visit what this router serves.
pub fn check_options<'a>(
    context: &Context<'a>,
    tls: &'a Node,
    provider: &str,
) -> Result<(), Refusal<'a>> {
    if let Some(unknown) = refuse_unknown(tls, &["certResolver", "options"]) {
        return Err((unknown, "3lisx has nothing that corresponds to it".into()));
    }
    let options = &context.definitions.tls_options;
    let found = match tls.get("options").and_then(Node::text) {
        None | Some("" | "default") => options.find_anywhere("default"),
        Some(name) => {
            let found = options.find(name, provider);
            let missing = || (tls, format!("the files do not define {name:?}"));
            vec![found.ok_or_else(missing)?.0]
        }
    };
    for options in found {
        options.use_it();
        if let Some(unknown) = refuse_unknown(options, &["clientAuth"]) {
            return Err((unknown, "3lisx has nothing that corresponds to it".into()));
        }
        let Some(visitors) = options.get("clientAuth") else {
            continue;
        };
        let kind = visitors.get("clientAuthType").and_then(Node::text);
        if kind != Some("NoClientCert") {
            let message = "3lisx cannot ask visitors for a certificate, so what this protects is \
                           left out";
            return Err((visitors, message.into()));
        }
    }
    Ok(())
}

/// The certificate for a host. `tls` contains the settings of all its routers.
pub fn find<'a>(
    context: &mut Context<'a>,
    tls: &[&'a Node],
    place: &'a Node,
    host: &str,
) -> Result<Source, Refusal<'a>> {
    let mut resolvers = tls.iter().filter_map(|tls| tls.get("certResolver"));
    match resolvers.next() {
        Some(resolver) => automatic(context, resolver, host),
        None => from_files(context, place, host),
    }
}

fn automatic<'a>(
    context: &mut Context<'a>,
    place: &'a Node,
    host: &str,
) -> Result<Source, Refusal<'a>> {
    let name = place.text().unwrap_or_default();
    let resolvers = &context.definitions.resolvers;
    let Some((resolver, _)) = resolvers.find(name, "file") else {
        return Err((place, format!("the files do not define {name:?}")));
    };
    resolver.use_it();
    let Some(acme) = resolver.get("acme") else {
        return Err((resolver, "3lisx only knows ACME".into()));
    };
    if let Some(unknown) =
        refuse_unknown(resolver, &["acme"]).or_else(|| refuse_unknown(acme, &["caServer"]))
    {
        return Err((unknown, "3lisx has nothing that corresponds to it".into()));
    }
    if host.starts_with("*.") {
        let message = "3lisx cannot obtain certificates for wildcards, only use them from files";
        return Err((place, message.into()));
    }
    let authority = acme.get("caServer").and_then(Node::text);
    let authority = authority.unwrap_or(USUAL_AUTHORITY);
    let chosen = context.authority.get_or_insert_with(|| authority.into());
    if chosen != authority {
        let message = "3lisx only uses one certificate authority, and another site has a \
                       different one";
        return Err((place, message.into()));
    }
    let message = "3lisx obtains the certificate after you have agreed to the terms of the \
                   authority in the result";
    context.notes.add(Differs, acme, message);
    Ok(Source::Automatic)
}

fn from_files<'a>(
    context: &mut Context<'a>,
    place: &'a Node,
    host: &str,
) -> Result<Source, Refusal<'a>> {
    let (node, others) = match &context.definitions.certificates[..] {
        [] => {
            let message = "HTTPS needs a certificate, Traefik uses one that no browser trusts";
            return Err((place, message.into()));
        }
        [first, others @ ..] => (*first, others.len()),
    };
    if others > 0 {
        let message = "Traefik looks into its certificates to find the one for a host, please \
                       enter it yourself";
        return Err((node, message.into()));
    }
    let file = |name| {
        let file = node.get(name).and_then(Node::text);
        // Both could also contain the certificate and the key themselves.
        let file = file.filter(|file| file.starts_with('/') && !file.contains(char::is_control));
        let message = "only files with their whole path are possible";
        file.map(str::to_owned)
            .ok_or_else(|| (node, message.into()))
    };
    let (chain, key) = (Some(file("certFile")?), Some(file("keyFile")?));
    let name = certificate_for(&mut context.certificates, host, chain, key);
    Ok(Source::Files(name))
}
