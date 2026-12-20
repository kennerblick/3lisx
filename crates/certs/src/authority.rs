mod client;

use std::time::Duration;

use elisx_config::Acme;
use elisx_proxy::{Challenges, PublishedAnswer, with_causes};
use elisx_tls::CertifiedKey;
use instant_acme::{
    Account, AuthorizationStatus, CertificateIdentifier, ChallengeType, Error, Identifier,
    NewAccount, NewOrder, Order, OrderStatus, RetryPolicy,
};
use rcgen::{CertificateParams, DistinguishedName, KeyPair, PKCS_ECDSA_P384_SHA384};
use zeroize::Zeroizing;

use crate::{schedule::Period, store::Store};

const PATIENCE: RetryPolicy = RetryPolicy::new().timeout(Duration::from_secs(90));

/// A certificate authority at which 3lisx has an account.
pub struct Authority {
    account: Account,
}

/// What the authority recommends for a certificate (ACME Renewal Information).
pub struct Advice {
    pub window: Period,
    pub ask_again_after: Duration,
    /// Marks an order as renewal, which is then exempt from rate limits.
    pub replaces: CertificateIdentifier<'static>,
}

impl Authority {
    /// Creates an account on first use.
    pub async fn connect(acme: &Acme, store: &Store) -> Result<Self, String> {
        let builder = Account::builder_with_http(Box::new(client::HttpsClient::new()?));
        if let Some(credentials) = store.account()? {
            let credentials = serde_json::from_slice(&credentials)
                .map_err(|_| "the stored account is damaged".to_owned())?;
            let account = builder.from_credentials(credentials).await.map_err(text)?;
            return Ok(Self { account });
        }
        let new = NewAccount {
            contact: &[],
            terms_of_service_agreed: acme.terms_of_service_agreed,
            only_return_existing: false,
        };
        let (account, credentials) = builder
            .create(&new, acme.directory.clone(), None)
            .await
            .map_err(text)?;
        let credentials = serde_json::to_vec(&credentials).map(Zeroizing::new);
        let credentials = credentials.map_err(|e| e.to_string())?;
        store.save_account(&credentials)?;
        Ok(Self { account })
    }

    /// `None` if the authority gives no advice, for this certificate or at all.
    pub async fn advice(&self, certificate: &CertifiedKey) -> Result<Option<Advice>, String> {
        let leaf = certificate.end_entity_cert().ok();
        let Some(id) = leaf.and_then(|leaf| CertificateIdentifier::try_from(leaf).ok()) else {
            return Ok(None);
        };
        let id = id.into_owned();
        let (info, ask_again_after) = match self.account.renewal_info(&id).await {
            Ok(answer) => answer,
            Err(Error::Unsupported(_)) => return Ok(None),
            Err(error) => return Err(text(error)),
        };
        Ok(Some(Advice {
            window: Period {
                start: info.suggested_window.start.into(),
                end: info.suggested_window.end.into(),
            },
            ask_again_after,
            replaces: id,
        }))
    }

    /// Returns a new key and the certificate chain as PEM.
    pub async fn order(
        &self,
        hosts: &[String],
        replaces: Option<CertificateIdentifier<'static>>,
        challenges: &Challenges,
    ) -> Result<Zeroizing<String>, String> {
        let identifiers: Vec<_> = hosts.iter().cloned().map(Identifier::Dns).collect();
        let mut request = NewOrder::new(&identifiers);
        if let Some(replaces) = replaces {
            request = request.replaces(replaces);
        }
        let mut order = self.account.new_order(&request).await.map_err(text)?;
        prove_control(&mut order, challenges).await?;

        let (key, request) = signing_request(hosts).map_err(|e| e.to_string())?;
        order.finalize_csr(&request).await.map_err(text)?;
        let chain = order.poll_certificate(&PATIENCE).await.map_err(text)?;
        let key = Zeroizing::new(key.serialize_pem());
        // With the right size at once, because growing would leave copies of the key behind.
        let mut pem = Zeroizing::new(String::with_capacity(key.len() + chain.len()));
        pem.push_str(&key);
        pem.push_str(&chain);
        Ok(pem)
    }
}

/// Answers the questions of the authority for all hosts of the order.
async fn prove_control(order: &mut Order, challenges: &Challenges) -> Result<(), String> {
    let _answers = answer_challenges(order, challenges).await?;
    match order.poll_ready(&PATIENCE).await.map_err(text)? {
        OrderStatus::Ready | OrderStatus::Valid => Ok(()),
        _ => Err(refusal(order).await),
    }
}

async fn answer_challenges(
    order: &mut Order,
    challenges: &Challenges,
) -> Result<Vec<PublishedAnswer>, String> {
    let mut answers = Vec::new();
    let mut authorizations = order.authorizations();
    while let Some(authorization) = authorizations.next().await {
        let mut authorization = authorization.map_err(text)?;
        if authorization.status == AuthorizationStatus::Valid {
            continue;
        }
        let mut challenge = authorization
            .challenge(ChallengeType::Http01)
            .ok_or("the authority does not offer the HTTP-01 challenge")?;
        let answer = challenge.key_authorization();
        answers.push(challenges.publish(&challenge.token, answer.as_str()));
        challenge.set_ready().await.map_err(text)?;
    }
    Ok(answers)
}

/// Why the authority did not accept the answers.
async fn refusal(order: &mut Order) -> String {
    let mut reasons = Vec::new();
    let mut authorizations = order.authorizations();
    while let Some(Ok(mut authorization)) = authorizations.next().await {
        let Ok(state) = authorization.refresh().await else {
            continue;
        };
        let host = state.identifier().to_string();
        let problems = state.challenges.iter().filter_map(|c| c.error.as_ref());
        reasons.extend(problems.map(|problem| format!("{host}: {problem}")));
    }
    if reasons.is_empty() {
        return "the authority refused the order without a reason".into();
    }
    reasons.join(", ")
}

fn signing_request(hosts: &[String]) -> Result<(Zeroizing<KeyPair>, Vec<u8>), rcgen::Error> {
    let key = Zeroizing::new(KeyPair::generate_for(&PKCS_ECDSA_P384_SHA384)?);
    let mut params = CertificateParams::new(hosts)?;
    params.distinguished_name = DistinguishedName::new();
    let request = params.serialize_request(&*key)?;
    Ok((key, request.der().to_vec()))
}

fn text(error: Error) -> String {
    with_causes(&error)
}
