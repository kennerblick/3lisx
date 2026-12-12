use std::collections::HashMap;

/// Values by host name. Exact names win over wildcards, and a wildcard stands
/// for exactly one label.
#[derive(Debug, Clone)]
pub struct HostMap<T>(HashMap<String, T>);

impl<T> HostMap<T> {
    pub fn get(&self, host: &str) -> Option<&T> {
        let host = host.to_ascii_lowercase();
        self.0.get(&host).or_else(|| {
            let (_, parent) = host.split_once('.')?;
            self.0.get(&format!("*.{parent}"))
        })
    }
}

impl<T> FromIterator<(String, T)> for HostMap<T> {
    fn from_iter<I: IntoIterator<Item = (String, T)>>(entries: I) -> Self {
        Self(
            entries
                .into_iter()
                .map(|(host, value)| (host.to_ascii_lowercase(), value))
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_names_win_and_wildcards_cover_one_label() {
        let map: HostMap<&str> = [
            ("*.example.com".to_owned(), "wildcard"),
            ("WWW.example.com".to_owned(), "exact"),
        ]
        .into_iter()
        .collect();

        assert_eq!(map.get("www.example.com"), Some(&"exact"));
        assert_eq!(map.get("API.Example.com"), Some(&"wildcard"));
        assert_eq!(map.get("example.com"), None);
        assert_eq!(map.get("a.b.example.com"), None);
    }
}
