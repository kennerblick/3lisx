use std::{net::SocketAddr, path::Path, sync::Arc, time::Duration};

use axum::{Extension, Router};
use elisx_proxy::event;
use elisx_tls::management_config;
use hyper::server::conn::http1;
use hyper_util::{rt::TokioIo, service::TowerToHyperService};
use tokio::{
    net::{TcpListener, TcpStream},
    task::JoinSet,
    time::{sleep, timeout},
};
use tokio_rustls::TlsAcceptor;

use crate::{
    api::{App, Client, routes},
    certificate::{fingerprint, load_or_create},
    config_file::ConfigFile,
    database::Database,
    login::Login,
};

const CONNECTIONS: usize = 64;
const HANDSHAKE: Duration = Duration::from_secs(10);
/// For a whole connection with all its requests.
const PATIENCE: Duration = Duration::from_secs(60);

/// Serves the API until `stop` is ready. `state` is the directory of the database
/// and the certificate.
pub async fn serve(
    address: SocketAddr,
    config: &Path,
    state: &Path,
    stop: impl Future<Output = ()>,
) -> Result<(), String> {
    let database = Arc::new(Database::open(state)?);
    let app = App {
        login: Arc::new(Login::new(database.clone())),
        checks: Arc::default(),
        database,
        file: Arc::new(ConfigFile::new(config.into())),
        scan: Arc::default(),
    };
    let certificate = load_or_create(state)?;
    let socket = TcpListener::bind(address)
        .await
        .map_err(|e| format!("cannot listen on {address}: {e}"))?;
    event("certificate fingerprint", fingerprint(&certificate));
    event("listening", address);
    let tls = management_config(certificate).map_err(|e| e.to_string())?;
    let file = app.file.clone();
    tokio::select! {
        () = accept(socket, TlsAcceptor::from(Arc::new(tls)), routes(app)) => {}
        () = stop => {}
    }
    let _ = file.no_changes().await;
    Ok(())
}

async fn accept(socket: TcpListener, tls: TlsAcceptor, api: Router) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            _ = connections.join_next(), if !connections.is_empty() => {}
            accepted = socket.accept(), if connections.len() < CONNECTIONS => match accepted {
                Ok((stream, client)) => {
                    let api = api.clone().layer(Extension(Client(client.ip())));
                    let connection = serve_one(stream, tls.clone(), api);
                    connections.spawn(timeout(PATIENCE, connection));
                }
                // Most likely too many open files.
                Err(_) => sleep(Duration::from_millis(100)).await,
            }
        }
    }
}

async fn serve_one(stream: TcpStream, tls: TlsAcceptor, api: Router) {
    if let Ok(Ok(stream)) = timeout(HANDSHAKE, tls.accept(stream)).await {
        let _ = http1::Builder::new()
            .serve_connection(TokioIo::new(stream), TowerToHyperService::new(api))
            .await;
    }
}
