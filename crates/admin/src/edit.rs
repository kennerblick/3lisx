//! Changes single sites in the text of a configuration. Comments and everything else
//! stay as they are.

use std::{error::Error, mem};

use elisx_config::{Config, Site, parse};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, ser::to_document};

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

const SITES: &str = "site";
const ROUTES: &str = "route";

/// Replaces the site with this name, or adds it at the end.
pub fn put_site(text: &str, name: &str, site: &Site) -> Result<String> {
    let config = parse(text)?;
    let mut document: DocumentMut = text.parse()?;
    let mut sites = take_tables(&mut document, SITES);
    let new = to_table(site)?;
    let index = find_site(&config, name);
    match index.and_then(|i| Some((sites.get_mut(i)?, &config.sites[i]))) {
        Some((table, old)) => update_site(table, to_table(old)?, new),
        None => {
            let mut table = Table::new();
            update_site(&mut table, Table::new(), new);
            sites.push(table);
        }
    }
    document.insert(SITES, Item::ArrayOfTables(sites));
    Ok(document.to_string())
}

/// `None` if there is no site with this name.
pub fn remove_site(text: &str, name: &str) -> Result<Option<String>> {
    let Some(index) = find_site(&parse(text)?, name) else {
        return Ok(None);
    };
    let mut document: DocumentMut = text.parse()?;
    let mut sites = take_tables(&mut document, SITES);
    sites.remove(index);
    document.insert(SITES, Item::ArrayOfTables(sites));
    Ok(Some(document.to_string()))
}

pub fn find_site(config: &Config, name: &str) -> Option<usize> {
    let mut names = config.sites.iter().map(|site| site.name.as_deref());
    names.position(|other| other == Some(name))
}

/// Changes a site from `old` to `new`. Routes are recognised by their path.
fn update_site(table: &mut Table, mut old: Table, mut new: Table) {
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
        if let (Some(before), Some(value)) = (place.as_value(), value.as_value_mut()) {
            *value.decor_mut() = before.decor().clone();
        }
        *place = value;
    }
}

fn to_table(site: &Site) -> Result<Table> {
    Ok(to_document(site)?.as_table().clone())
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
        assert_eq!(put_site(TEXT, "shop", &shop()).unwrap(), TEXT);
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
        assert_eq!(put_site(TEXT, "shop", &shop).unwrap(), expected);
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
        let text = put_site(TEXT, "shop", &new).unwrap();
        let sites = parse(&text).unwrap().sites;
        let paths: Vec<_> = sites[0].routes.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(paths, ["/", "/old", "/pay"], "{text}");
        assert_eq!(sites[1].hosts, ["blog.example"]);
        assert!(text.contains("# Payment\n[[site.route]]\npath = \"/pay\""));

        let text = put_site(&text, "shop", &shop()).unwrap();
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
        let text = put_site(TEXT, "new", &new).unwrap();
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
        assert_eq!(remove_site(&text, "new").unwrap().unwrap(), TEXT);
        assert!(remove_site(TEXT, "new").unwrap().is_none());

        let first = put_site("version = 1\n", "new", &new).unwrap();
        assert_eq!(parse(&first).unwrap().sites.len(), 1);
    }

    #[test]
    fn inline_lists_can_be_changed() {
        let text = r#"version = 1
site = [{ name = "shop", hosts = ["a.example"], listeners = ["http"], route = [{ path = "/", root = "/a" }] }]
"#;
        let text = put_site(text, "shop", &shop()).unwrap();
        let config = parse(&text).unwrap();
        assert_eq!(config.sites[0].hosts, ["shop.example"]);
        assert_eq!(config.sites[0].routes.len(), 2);
    }
}
