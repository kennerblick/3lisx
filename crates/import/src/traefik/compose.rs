use super::{
    Source,
    tree::{DEEPEST, Node, Value},
};
use crate::{Level::LeftOut, note::Notes};

/// Settings of Traefik itself that show that a container runs it.
const TRAEFIK: [&str; 3] = ["--entrypoints.", "--certificatesresolvers.", "--providers."];

/// Finds the settings of Traefik in a Compose file, which are labels and arguments.
pub fn read(notes: &mut Notes, file: &Node) -> Result<Vec<Source>, String> {
    let mut sources = Vec::new();
    if let Some(include) = file.get("include") {
        notes.add(LeftOut, include, ONLY_THIS_FILE);
    }
    let containers = file.get("services").map(Node::entries).unwrap_or_default();
    for (name, container) in containers {
        if let Some(extends) = container.get("extends") {
            notes.add(LeftOut, extends, ONLY_THIS_FILE);
        }
        let labels = [
            container.get("labels"),
            container.find(&["deploy", "labels"]),
        ];
        let labels = labels.into_iter().flatten().flat_map(assignments);
        let labels: Vec<_> = labels
            .filter(|(label, ..)| label.to_ascii_lowercase().starts_with("traefik."))
            .collect();
        if !labels.is_empty() {
            let root = tree(&labels, container, "traefik.")?;
            sources.push(Source::of_container(root, name));
        }

        let arguments = container.get("command").map(arguments).unwrap_or_default();
        let is_traefik = |(name, ..): &Assignment| {
            let name = name.to_ascii_lowercase();
            TRAEFIK.iter().any(|start| name.starts_with(start))
        };
        if arguments.iter().any(is_traefik) {
            sources.push(Source::of_files(tree(&arguments, container, "--")?));
        }
        let environment = container.get("environment").map(assignments);
        for (variable, _, setting) in environment.unwrap_or_default() {
            if variable.starts_with("TRAEFIK_") {
                let message = "settings from environment variables are not read";
                notes.add(LeftOut, setting, message);
            }
        }
    }
    Ok(sources)
}

const ONLY_THIS_FILE: &str =
    "other files are not read, import the output of \"docker compose config\" instead";

/// Name, value and where both come from.
type Assignment<'a> = (String, String, &'a Node);

/// Both `name: value` and `- name=value` are possible.
fn assignments(node: &Node) -> Vec<Assignment<'_>> {
    let Value::List(items) = &node.value else {
        let entries = node.entries().iter();
        let text = |node: &Node| node.text().unwrap_or_default().to_owned();
        return entries.map(|(k, v)| (k.clone(), text(v), v)).collect();
    };
    let assignment = |item| {
        let text = Node::text(item)?;
        let (name, value) = text.split_once('=').unwrap_or((text, ""));
        Some((name.to_owned(), value.to_owned(), item))
    };
    items.iter().filter_map(assignment).collect()
}

/// Those of a command that begin with `--`. Without a value, they switch something on.
fn arguments(command: &Node) -> Vec<Assignment<'_>> {
    let words: Vec<(&str, &Node)> = match command.text() {
        Some(text) => text
            .split_whitespace()
            .map(|word| (word, command))
            .collect(),
        None => {
            let items = command.elements().into_iter();
            items
                .filter_map(|item| Some((item.text()?, item)))
                .collect()
        }
    };
    let trim = |word: &str| word.replace(['"', '\''], "");
    let mut words = words.into_iter().peekable();
    let mut result = Vec::new();
    while let Some((word, node)) = words.next() {
        let word = trim(word);
        if !word.starts_with("--") {
            continue;
        }
        let (name, value) = match word.split_once('=') {
            Some((name, value)) => (name.to_owned(), value.to_owned()),
            None => {
                let value = words.next_if(|(next, _)| !trim(next).starts_with('-'));
                let value = value.map_or("true".into(), |(value, _)| trim(value));
                (word, value)
            }
        };
        result.push((name, value, node));
    }
    result
}

/// Builds the tree that the names describe, as in `http.routers.app.rule`. All of them
/// begin with `start`.
fn tree(assignments: &[Assignment], container: &Node, start: &str) -> Result<Node, String> {
    let mut tree = container.with(Value::Map(Vec::new()));
    for (name, value, place) in assignments {
        let value = fixed(value).filter(|_| fixed(name).is_some());
        let value = value.ok_or_else(|| {
            place.problem(
                "only Compose knows the value of this variable, import the output of \
                 \"docker compose config\" instead",
            )
        })?;
        let name = name[start.len()..].replace('[', ".[");
        let names: Vec<&str> = name.split('.').collect();
        if names.len() > DEEPEST {
            return Err(place.problem("too many settings inside each other"));
        }
        tree.insert(&names, place.with(Value::Text(value)));
    }
    tree.name(start.trim_end_matches('.').to_owned())?;
    tree.check_names()?;
    Ok(tree)
}

/// The text that Compose passes on, unless it contains a variable. `$$` means `$`.
fn fixed(text: &str) -> Option<String> {
    let has_variable = text.replace("$$", "").contains('$');
    (!has_variable).then(|| text.replace("$$", "$"))
}
