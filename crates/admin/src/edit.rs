//! Changes single parts in the text of a configuration. Comments and everything else
//! stay as they are.

use std::{error::Error, mem};

use elisx_config::{Certificate, Config, Site, Upstream, parse};
use serde::{Serialize, de::DeserializeOwned};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, ser::to_document};

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

const ROUTES: &str = "route";

/// Something with a name, of which a configuration has several.
pub trait Part: Serialize + DeserializeOwned {
    const KEY: &str;
    fn all(config: &Config) -> &[Self];
    fn name(&self) -> Option<&str>;
}

impl Part for Certificate {
    const KEY: &str = "certificate";
    fn all(config: &Config) -> &[Self] {
        &config.certificates
    }
    fn name(&self) -> Option<&str> {
        Some(&self.name)
    }
}

impl Part for Upstream {
    const KEY: &str = "upstream";
    fn all(config: &Config) -> &[Self] {
        &config.upstreams
    }
    fn name(&self) -> Option<&str> {
        Some(&self.name)
    }
}

impl Part for Site {
    const KEY: &str = "site";
    fn all(config: &Config) -> &[Self] {
        &config.sites
    }
    fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
}

/// Replaces the part with this name, or adds it at the end.
pub fn put<T: Part>(text: &str, part: &T) -> Result<String> {
    let config = parse(text)?;
    let mut document: DocumentMut = text.parse()?;
    let mut tables = take_tables(&mut document, T::KEY);
    let new = to_table(part)?;
    let index = part.name().and_then(|name| find::<T>(&config, name));
    match index.and_then(|i| Some((tables.get_mut(i)?, &T::all(&config)[i]))) {
        Some((table, old)) => update(table, to_table(old)?, new),
        None => {
            let mut table = Table::new();
            update(&mut table, Table::new(), new);
            tables.push(table);
        }
    }
    document.insert(T::KEY, Item::ArrayOfTables(tables));
    Ok(document.to_string())
}

/// `None` if there is no part with this name.
pub fn remove<T: Part>(text: &str, name: &str) -> Result<Option<String>> {
    let Some(index) = find::<T>(&parse(text)?, name) else {
        return Ok(None);
    };
    let mut document: DocumentMut = text.parse()?;
    let mut tables = take_tables(&mut document, T::KEY);
    tables.remove(index);
    document.insert(T::KEY, Item::ArrayOfTables(tables));
    Ok(Some(document.to_string()))
}

pub fn find<T: Part>(config: &Config, name: &str) -> Option<usize> {
    let mut names = T::all(config).iter().map(Part::name);
    names.position(|other| other == Some(name))
}

/// Changes a table from `old` to `new`. Routes of a site are recognised by their path.
fn update(table: &mut Table, mut old: Table, mut new: Table) {
    let described = take_tables(&mut old, ROUTES);
    let written = take_tables(table, ROUTES);
    let mut known: Vec<(Table, Table)> = described.into_iter().zip(written).collect();
    let mut routes = ArrayOfTables::new();
    for route in take_tables(&mut new, ROUTES) {
        let path = text_of(&route, "path");
        let index = known
            .iter()
            .position(|(old, _)| text_of(old, "path") == path);
        let (old, mut table) = match index {
            Some(index) => known.remove(index),
            None => Default::default(),
        };
        update_values(&mut table, &old, &route);
        // Otherwise it would be written where it was before.
        table.set_position(None);
        routes.push(table);
    }
    update_values(table, &old, &new);
    table.insert(ROUTES, Item::ArrayOfTables(routes));
}

/// Only touches what differs, so that the way the rest is written stays.
fn update_values(table: &mut Table, old: &Table, new: &Table) {
    for (key, _) in old.iter().filter(|(key, _)| !new.contains_key(key)) {
        table.remove(key);
    }
    for (key, _) in new {
        let mut value = new[key].clone();
        if text_of(old, key) == text_of(new, key) {
            continue;
        }
        let place = table.entry(key).or_insert(Item::None);
        if let (Some(table), Some(old), Some(new)) = (
            place.as_table_mut(),
            old.get(key).and_then(as_table),
            as_table(&value),
        ) {
            update_values(table, &old, &new);
            continue;
        }
        if let (Some(before), Some(value)) = (place.as_value(), value.as_value_mut()) {
            *value.decor_mut() = before.decor().clone();
        }
        *place = value;
    }
}

fn to_table(part: &impl Part) -> Result<Table> {
    Ok(to_document(part)?.as_table().clone())
}

fn as_table(item: &Item) -> Option<Table> {
    item.clone().into_table().ok()
}

fn text_of(table: &Table, key: &str) -> Option<String> {
    table.get(key).map(ToString::to_string)
}

/// Both ways to write a list of tables are possible: `[[site]]` and `site = [{ … }]`.
fn take_tables(table: &mut Table, key: &str) -> ArrayOfTables {
    let item = table.get_mut(key).map(mem::take).unwrap_or_default();
    item.into_array_of_tables().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const TEXT: &str = r#"# Ask Kim before changes
version = 1

# The shop
[[site]]
name = "shop"
hosts = ["shop.example"] # since 2019
listeners = [ "https" ]
certificate = "shop"

# Payment
[[site.route]]
path = "/pay"
upstream = "pay" # slow

[[site.route]]
path = "/"
root = "/srv/shop"

[[site]]
hosts = ["blog.example"]
listeners = ["https"]
[[site.route]]
path = "/"
upstream = "blog"

# The end
"#;

    fn site(value: serde_json::Value) -> Site {
        serde_json::from_value(value).unwrap()
    }

    fn shop() -> Site {
        parse(TEXT).unwrap().sites.remove(0)
    }

    #[test]
    fn same_content_changes_nothing() {
        assert_eq!(put(TEXT, &shop()).unwrap(), TEXT);
    }

    #[test]
    fn only_the_difference_is_written() {
        let mut shop = shop();
        shop.hosts.push("www.shop.example".into());
        shop.certificate = None;
        shop.routes[0].upstream = Some("fast".into());
        let expected = TEXT
            .replace(
                r#"["shop.example"]"#,
                r#"["shop.example", "www.shop.example"]"#,
            )
            .replace("certificate = \"shop\"\n", "")
            .replace(r#""pay" #"#, r#""fast" #"#);
        assert_eq!(put(TEXT, &shop).unwrap(), expected);
    }

    #[test]
    fn routes_can_be_added_moved_and_removed() {
        let new = site(json!({
            "name": "shop",
            "hosts": ["shop.example"],
            "listeners": ["https"],
            "certificate": "shop",
            "route": [
                { "path": "/", "root": "/srv/shop" },
                { "path": "/old", "redirect": "https://{host}/" },
                { "path": "/pay", "upstream": "pay" },
            ],
        }));
        let text = put(TEXT, &new).unwrap();
        let sites = parse(&text).unwrap().sites;
        let paths: Vec<_> = sites[0].routes.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(paths, ["/", "/old", "/pay"], "{text}");
        assert_eq!(sites[1].hosts, ["blog.example"]);
        assert!(text.contains("# Payment\n[[site.route]]\npath = \"/pay\""));

        let text = put(&text, &shop()).unwrap();
        assert!(!text.contains("/old"));
    }

    #[test]
    fn site_is_added_and_removed() {
        let new = site(json!({
            "name": "new",
            "hosts": ["new.example"],
            "listeners": ["http"],
            "route": [{ "path": "/", "upstream": "app" }],
        }));
        let text = put(TEXT, &new).unwrap();
        let added = r#"
[[site]]
name = "new"
hosts = ["new.example"]
listeners = ["http"]

[[site.route]]
path = "/"
upstream = "app"
"#;
        assert!(text.contains(added), "{text}");
        assert_eq!(parse(&text).unwrap().sites.len(), 3);
        assert_eq!(remove::<Site>(&text, "new").unwrap().unwrap(), TEXT);
        assert!(remove::<Site>(TEXT, "new").unwrap().is_none());

        let first = put("version = 1\n", &new).unwrap();
        assert_eq!(parse(&first).unwrap().sites.len(), 1);
    }

    #[test]
    fn upstreams_and_certificates_are_changed() {
        let text = r#"version = 1

[[upstream]] # fast
name = "app"
servers = ["http://localhost:1"] # rack 3
[upstream.check]
path = "/health" # slow

[[certificate]]
name = "old"
chain = "chain.pem"
key = "key.pem"
"#;
        let mut app = parse(text).unwrap().upstreams.remove(0);
        assert_eq!(put(text, &app).unwrap(), text);
        app.servers.push("http://localhost:2".into());
        app.check.as_mut().unwrap().path = "/ready".into();
        let expected = text
            .replace(":1\"]", ":1\", \"http://localhost:2\"]")
            .replace("/health", "/ready");
        assert_eq!(put(text, &app).unwrap(), expected);

        app.name = "second".into();
        let new = json!({ "name": "new", "acme": true });
        let new: Certificate = serde_json::from_value(new).unwrap();
        let text = put(&put(text, &app).unwrap(), &new).unwrap();
        assert!(text.contains("[[certificate]]\nname = \"new\"\nacme = true\n"));
        let config = parse(&text).unwrap();
        assert_eq!(config.upstreams[1].check.as_ref().unwrap().path, "/ready");
        let text = remove::<Upstream>(&text, "app").unwrap().unwrap();
        let text = remove::<Certificate>(&text, "old").unwrap().unwrap();
        let config = parse(&text).unwrap();
        assert_eq!(config.upstreams[0].name, "second");
        assert!(config.certificates[0].acme);
    }

    #[test]
    fn headers_are_changed_one_by_one() {
        let headers = "[site.headers]\nServer = \"\" # secret\nX-Old = \"1\"\n\n# Payment";
        let text = TEXT.replace("# Payment", headers);
        let mut shop = parse(&text).unwrap().sites.remove(0);
        assert_eq!(put(&text, &shop).unwrap(), text);

        shop.headers.remove("X-Old");
        shop.headers.insert("X-New".into(), "2".into());
        let expected = text.replace("X-Old = \"1\"", "X-New = \"2\"");
        assert_eq!(put(&text, &shop).unwrap(), expected);

        shop.headers.clear();
        let text = put(&text, &shop).unwrap();
        assert!(!text.contains("headers"), "{text}");
        assert_eq!(parse(&text).unwrap().sites.len(), 2);
    }

    #[test]
    fn inline_lists_can_be_changed() {
        let text = r#"version = 1
site = [{ name = "shop", hosts = ["a.example"], listeners = ["http"], route = [{ path = "/", root = "/a" }] }]
"#;
        let text = put(text, &shop()).unwrap();
        let config = parse(&text).unwrap();
        assert_eq!(config.sites[0].hosts, ["shop.example"]);
        assert_eq!(config.sites[0].routes.len(), 2);
    }
}
