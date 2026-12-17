use super::{Context, Place, section::Reason, server::Server};
use crate::{
    Level::Differs,
    certificate::{Source, TERMS, USUAL_AUTHORITY, certificate_for, choose_authority},
    directive::Directive,
};

/// Whether a server speaks HTTPS.
pub fn is_https<'a>(server: &Server<'a>) -> Result<bool, Reason<'a>> {
    let Some(line) = server.last("sslengine") else {
        return Ok(false);
    };
    match line.argument(0).to_lowercase().as_str() {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err((line, "only on and off are possible".into())),
    }
}

/// The certificate for a host.
pub fn certificate<'a>(
    context: &mut Context<'a>,
    server: &Server<'a>,
    place: &Place,
) -> Result<Source, Reason<'a>> {
    if let Some(line) = server.last("sslverifyclient")
        && !line.argument(0).eq_ignore_ascii_case("none")
    {
        let message = "3lisx cannot ask visitors for a certificate";
        return Err((line, message.into()));
    }
    if let Some(chain) = server.named("sslcertificatefile").next() {
        return from_files(context, server, place, chain);
    }
    let is_managed = |line: &&Directive| {
        let mut names = line.arguments.iter();
        names.any(|name| name.eq_ignore_ascii_case(&place.host))
    };
    let managed = server.all("mdomain").find(is_managed);
    let managed = managed.or_else(|| server.all("<mdomainset>").find(is_managed));
    let Some(line) = managed.filter(|_| !place.host.starts_with("*.")) else {
        let message = "HTTPS needs a certificate, and there is none for this host";
        return Err((server.line, message.into()));
    };
    if let Some(inner) = line.children().first() {
        let message = "only common settings for all certificates are possible";
        return Err((inner, message.into()));
    }
    let authority = server.last("mdcertificateauthority");
    let authority = match authority.map(|line| (line, line.argument(0))) {
        None => USUAL_AUTHORITY,
        Some((_, "letsencrypt" | "LetsEncrypt")) => USUAL_AUTHORITY,
        Some((_, address)) if address.starts_with("https://") => address,
        Some((line, _)) => {
            let message = "only the complete address of an authority is possible";
            return Err((line, message.into()));
        }
    };
    let choice = choose_authority(&mut context.authority, authority);
    choice.map_err(|message| (line, message.into()))?;
    context.notes.add(Differs, line, TERMS);
    Ok(Source::Automatic)
}

fn from_files<'a>(
    context: &mut Context<'a>,
    server: &Server<'a>,
    place: &Place,
    chain: &'a Directive,
) -> Result<Source, Reason<'a>> {
    let Some(key) = server.named("sslcertificatekeyfile").next() else {
        let message = "3lisx needs the private key in a file of its own";
        return Err((chain, message.into()));
    };
    if server.named("sslcertificatefile").nth(1).is_some() {
        let message = "3lisx uses one certificate for a site, the first one";
        context.notes.add(Differs, chain, message);
    }
    if let Some(line) = server.last("sslcertificatechainfile") {
        let message = "visitors need these certificates, so add them to the end of the file with \
                       the certificate";
        context.notes.add(Differs, line, message);
    }
    let mut files = Vec::new();
    for line in [chain, key] {
        let file = line.argument(0);
        if file.is_empty() || file.contains("${") || file.contains("://") {
            return Err((line, "only names of files are possible".into()));
        }
        files.push(context.directory.join(file).display().to_string());
    }
    let key = files.pop();
    let name = certificate_for(&mut context.certificates, &place.host, files.pop(), key);
    Ok(Source::Files(name))
}
