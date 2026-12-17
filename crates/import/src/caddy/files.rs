use super::{Refusal, handlers::Scope, known, matcher::Part};
use crate::{
    Level::{Differs, NotNeeded},
    directive::Directive,
    note::Notes,
};

/// The directories that `file_server` uses, and for which requests.
pub fn roots<'a>(
    notes: &mut Notes,
    line: &'a Directive,
    arguments: &[String],
    scope: &Scope<'a>,
) -> Result<Vec<(Part, &'a Directive)>, Refusal<'a>> {
    let mut roots = scope.roots.clone();
    match arguments {
        [] => {}
        [word] if word == "browse" => notes.add(Differs, line, "there are no directory listings"),
        _ => return Err((line, known::UNKNOWN.into())),
    }
    for inner in line.children() {
        let is_hidden = |name: &String| name.trim_start_matches("*/").starts_with('.');
        let (level, message) = match inner.name.as_str() {
            "root" => {
                roots = vec![(Part::everything(), inner)];
                continue;
            }
            "hide" if inner.arguments.iter().all(is_hidden) => (
                NotNeeded,
                "3lisx never delivers hidden files, except those in /.well-known",
            ),
            "index" if inner.arguments == ["index.html"] => continue,
            "index" => (Differs, "only index.html is delivered for a directory"),
            name => known::find("file_server", name).map_err(|e| (inner, e.into()))?,
        };
        notes.add(level, inner, message);
    }
    Ok(roots)
}

/// The directory of `root` to which 3lisx can append the whole path.
pub fn directory(root: &Directive, stripped: Option<&str>) -> Result<String, &'static str> {
    let directory = root.last_word();
    if !directory.starts_with('/') || directory.contains('{') {
        return Err("only absolute directories without placeholders are possible");
    }
    let Some(stripped) = stripped else {
        return Ok(directory.into());
    };
    let outer = directory.trim_end_matches('/').strip_suffix(stripped);
    let outer = outer.ok_or(
        "the directory must end with the path that handle_path removes, because 3lisx appends \
         the whole path",
    )?;
    Ok(if outer.is_empty() { "/" } else { outer }.into())
}

/// Whether `try_files` looks for the file, then for the directory, then for something
/// instead. 3lisx answers with status 404 there.
pub fn is_usual_fallback(files: &[String]) -> bool {
    let Some((last, files)) = files.split_last() else {
        return false;
    };
    let short = |file: &String| file.replace("{http.request.uri.path}", "{path}");
    let is_requested = |file: &String| {
        let usual = ["{path}", "{path}/", "{path}/index.html"];
        usual.contains(&short(file).as_str())
    };
    let is_fixed = !last.contains('{') && !last.contains(".php");
    files.first().is_some_and(|file| short(file) == "{path}")
        && files.iter().all(is_requested)
        && (is_fixed || is_requested(last))
}
