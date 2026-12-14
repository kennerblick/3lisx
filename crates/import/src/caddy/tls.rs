use super::{Context, Place, Refusal, known, options::is_local};
use crate::{
    Level::Differs,
    certificate::{Source, TERMS, USUAL_AUTHORITY, certificate_for, choose_authority},
    directive::Directive,
};

/// The certificate for a host of a site.
pub fn certificate<'a>(
    context: &mut Context<'a>,
    place: &Place<'a>,
) -> Result<Source, Refusal<'a>> {
    let mut files = None;
    let mut authority = context.options.authority.clone();
    let mut uses_own_authority = context.options.uses_own_authority;
    for line in place.site.named("tls") {
        match &line.arguments[..] {
            [] => {}
            [word] if word == "internal" => uses_own_authority = true,
            [word] if word == "force_automate" => {}
            [word] if word.contains('@') => {
                let message = "the authority does not get an address from 3lisx";
                context.notes.add(Differs, line, message);
            }
            [chain, key] => files = Some((line, [chain, key])),
            _ => return Err((line, known::UNKNOWN.into())),
        }
        for inner in line.children() {
            match inner.name.as_str() {
                "ca" => authority = Some(inner.argument(0).into()),
                "client_auth" => {
                    let message = "3lisx cannot ask visitors for a certificate";
                    return Err((inner, message.into()));
                }
                name => {
                    let found = known::find("tls", name);
                    let (level, message) = found.map_err(|e| (inner, e.into()))?;
                    context.notes.add(level, inner, message);
                }
            }
        }
    }
    if let Some((line, files)) = files {
        return from_files(context, line, &place.host, files);
    }
    let problem = if uses_own_authority || is_local(&place.host) {
        "HTTPS needs a certificate, and Caddy issues the one for this host itself"
    } else if !context.options.has_certificates {
        "HTTPS needs a certificate, and Caddy does not obtain one"
    } else if place.host.starts_with("*.") {
        "3lisx cannot obtain certificates for wildcards, only use them from files"
    } else {
        let authority = authority.as_deref().unwrap_or(USUAL_AUTHORITY);
        let choice = choose_authority(&mut context.authority, authority);
        choice.map_err(|message| (place.site, message.into()))?;
        context.notes.add(Differs, place.site, TERMS);
        return Ok(Source::Automatic);
    };
    Err((place.site, problem.into()))
}

fn from_files<'a>(
    context: &mut Context<'a>,
    line: &'a Directive,
    host: &str,
    files: [&String; 2],
) -> Result<Source, Refusal<'a>> {
    let is_fixed = |file: &&String| file.starts_with('/') && !file.contains('{');
    if !files.iter().all(is_fixed) {
        let message = "only files with their whole path are possible";
        return Err((line, message.into()));
    }
    let [chain, key] = files.map(|file| Some(file.clone()));
    let name = certificate_for(&mut context.certificates, host, chain, key);
    Ok(Source::Files(name))
}
