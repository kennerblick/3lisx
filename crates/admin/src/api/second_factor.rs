//! Users add and remove their own second factor.

use axum::{Extension, extract::State, http::StatusCode, response::IntoResponse};
use qrcodegen::{QrCode, QrCodeEcc};
use serde::Deserialize;
use serde_json::json;

use super::{
    Answer, App, Body, json_answer,
    session::{Client, read, refuse, session_of},
};
use crate::{
    caller::Caller, database::now, login::Proof, one_time_code::Secret, problem::Problem,
    secret::new_shared_secret, tokens::Role,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewFactor {
    password: String,
    secret: String,
    code: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Removal {
    password: String,
    code: String,
}

pub async fn show(State(app): State<App>, caller: Caller) -> Answer {
    caller.needs(Role::ReadOnly)?;
    session_of(&caller)?;
    let left = app.database.second_factor(&caller.account.name);
    let left = left.map_err(Problem::internal)?;
    let content = json!({ "active": left.is_some(), "recovery_codes": left.unwrap_or_default() });
    Ok(json_answer(&content))
}

/// Only proposes a secret. It counts as soon as the app has proved that it knows it.
pub async fn propose(caller: Caller) -> Answer {
    caller.needs(Role::ReadOnly)?;
    session_of(&caller)?;
    let secret = new_shared_secret().map_err(Problem::internal)?;
    let name = &caller.account.name;
    let uri = format!("otpauth://totp/3lisx:{name}?secret={secret}&issuer=3lisx");
    let picture = QrCode::encode_text(&uri, QrCodeEcc::Medium);
    let picture = picture.map_err(|e| Problem::internal(e.to_string()))?;
    let content = json!({ "secret": secret, "uri": uri, "qr_code": rows(&picture) });
    Ok(json_answer(&content))
}

fn rows(picture: &QrCode) -> Vec<String> {
    let row = |y| {
        let squares = (0..picture.size()).map(|x| picture.get_module(x, y));
        squares.map(|dark| if dark { '1' } else { '0' }).collect()
    };
    (0..picture.size()).map(row).collect()
}

pub async fn add(
    State(app): State<App>,
    Extension(Client(client)): Extension<Client>,
    caller: Caller,
    body: Body,
) -> Answer {
    caller.needs(Role::ReadOnly)?;
    let session = session_of(&caller)?;
    let NewFactor {
        password,
        secret,
        code,
    } = read(body)?;
    let key = Secret::parse(&secret).ok_or_else(|| {
        let message = "a secret has 32 letters and digits in Base32";
        Problem::new(StatusCode::BAD_REQUEST, message)
    })?;
    let Some(period) = key.period_of(&code, now()) else {
        return Err(refuse(&caller, Proof::WrongCode));
    };
    let name = &caller.account.name;
    if !app.login.check(client, name, &password).await? {
        return Err(refuse(&caller, Proof::WrongPassword));
    }
    let entry = caller.begin()?;
    let codes = app
        .database
        .add_second_factor(name, &secret, period, session);
    let codes = codes.map_err(Problem::internal).and_then(|codes| {
        let message = "there already is a second factor, remove it first";
        codes.ok_or_else(|| Problem::new(StatusCode::CONFLICT, message))
    });
    entry.finish(&codes, "added");
    Ok(json_answer(&json!({ "recovery_codes": codes? })))
}

pub async fn remove(
    State(app): State<App>,
    Extension(Client(client)): Extension<Client>,
    caller: Caller,
    body: Body,
) -> Answer {
    caller.needs(Role::ReadOnly)?;
    let session = session_of(&caller)?;
    let Removal { password, code } = read(body)?;
    let name = &caller.account.name;
    let proof = app.login.check_both(client, name, &password, &code).await?;
    if proof != Proof::Complete {
        return Err(refuse(&caller, proof));
    }
    let entry = caller.begin()?;
    let removed = app.database.remove_second_factor(name, session);
    let removed = removed.map_err(Problem::internal);
    entry.finish(&removed, "removed");
    removed?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
