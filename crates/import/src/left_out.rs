//! Importers that a build leaves out refuse with a reason, instead of being unknown.

use std::path::Path;

use crate::Import;

fn refuse(program: &str) -> Result<Import, String> {
    Err(format!(
        "this build of 3lisx-migrate has no importer for {program}"
    ))
}

#[cfg(not(feature = "caddy"))]
pub mod caddy {
    use super::*;

    pub fn import(_: &Path) -> Result<Import, String> {
        refuse("Caddy")
    }
}

#[cfg(not(feature = "haproxy"))]
pub mod haproxy {
    use super::*;

    pub fn import(_: &[&Path]) -> Result<Import, String> {
        refuse("HAProxy")
    }
}

#[cfg(not(feature = "traefik"))]
pub mod traefik {
    use super::*;

    pub fn import(_: &[&Path]) -> Result<Import, String> {
        refuse("Traefik")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[cfg(not(feature = "caddy"))]
    fn a_left_out_importer_says_so() {
        use std::path::Path;

        let refused = super::caddy::import(Path::new("Caddyfile")).unwrap_err();
        assert_eq!(
            refused,
            "this build of 3lisx-migrate has no importer for Caddy"
        );
    }
}
