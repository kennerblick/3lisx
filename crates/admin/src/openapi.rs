/// Describes the API. Written by hand, the tests compare it with the API.
pub const DOCUMENT: &str = include_str!("openapi.json");

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, net::Ipv4Addr, sync::Arc};

    use axum::{
        Extension, Router,
        http::{Method, Request, StatusCode},
    };
    use hyper::service::Service;
    use hyper_util::service::TowerToHyperService;
    use serde_json::Value;

    use super::DOCUMENT;
    use crate::{
        api::{App, Client, endpoints, routes},
        audit::Audit,
        config_file::ConfigFile,
        database::{Database, tests::Directory},
        login::Login,
        tokens::Role,
    };

    const METHODS: [Method; 5] = [
        Method::GET,
        Method::PUT,
        Method::POST,
        Method::DELETE,
        Method::PATCH,
    ];

    type Api = TowerToHyperService<Router>;

    async fn status(api: &Api, method: &Method, path: &str, token: &str) -> StatusCode {
        let request = Request::builder()
            .method(method)
            .uri(format!(
                "/api/v1{}",
                path.replace("{id}", "0").replace("{name}", "0")
            ))
            .header("authorization", format!("Bearer {token}"))
            .body(String::new());
        api.call(request.unwrap()).await.unwrap().status()
    }

    #[test]
    fn document_is_valid() {
        oas3::from_json(DOCUMENT).unwrap();
        let document: Value = serde_json::from_str(DOCUMENT).unwrap();
        let references = DOCUMENT.split("\"$ref\": \"#").skip(1);
        for reference in references.map(|rest| rest.split('"').next().unwrap()) {
            assert!(document.pointer(reference).is_some(), "{reference}");
        }
    }

    #[tokio::test]
    async fn describes_all_paths_methods_and_roles() {
        let directory = Directory::new("openapi");
        let database = Database::open(&directory.0).unwrap();
        let tokens = Role::ALL.map(|role| {
            let name = role.to_string();
            (role, database.create_token(&name, role, 1).unwrap())
        });
        let database = Arc::new(database);
        let api = routes(App {
            scan: Arc::default(),
            cooldowns: Arc::default(),
            checks: Arc::default(),
            login: Arc::new(Login::new(database.clone())),
            audit: Arc::new(Audit::new(database.clone())),
            exposed: false,
            database,
            file: Arc::new(ConfigFile::new(directory.0.join("missing.toml"))),
        });
        let client = Client(Ipv4Addr::LOCALHOST.into());
        let api = Api::new(api.layer(Extension(client)));

        let document: Value = serde_json::from_str(DOCUMENT).unwrap();
        let paths = document["paths"].as_object().unwrap();
        let described: BTreeSet<_> = paths.keys().map(String::as_str).collect();
        assert_eq!(
            described,
            endpoints().iter().map(|(path, _)| *path).collect()
        );

        for (path, operations) in paths {
            for method in &METHODS {
                let operation = &operations[method.as_str().to_lowercase()];
                let without_token = status(&api, method, path, "").await;
                if operation.is_null() {
                    assert_eq!(without_token, StatusCode::METHOD_NOT_ALLOWED);
                    continue;
                }
                let security = &operation["security"];
                if path == "/session" && *method == Method::POST {
                    assert_eq!(security.as_array().unwrap().len(), 0);
                    assert_eq!(without_token, StatusCode::FORBIDDEN, "no Origin");
                    continue;
                }
                assert_eq!(without_token, StatusCode::UNAUTHORIZED);
                assert_eq!(security[0]["token"], security[1]["session"]);
                let needed = security[0]["token"][0].as_str().unwrap();
                let needed: Role = needed.parse().unwrap();
                for (role, token) in &tokens {
                    let refused = status(&api, method, path, token).await == StatusCode::FORBIDDEN;
                    assert_eq!(refused, *role < needed, "{method} {path} as {role}");
                }
            }
        }
    }
}
