use std::{
    collections::HashMap,
    sync::{Arc, PoisonError, RwLock},
};

const PATH: &str = "/.well-known/acme-challenge/";

/// Answers with which a certificate authority recognises this server (HTTP-01).
/// Only known tokens are answered, everything else is routed as usual.
#[derive(Clone, Default)]
pub struct Challenges(Arc<RwLock<HashMap<String, String>>>);

impl Challenges {
    /// The answer is given until the returned value is dropped.
    #[must_use]
    pub fn publish(&self, token: &str, answer: &str) -> PublishedAnswer {
        let mut answers = self.0.write().unwrap_or_else(PoisonError::into_inner);
        answers.insert(token.into(), answer.into());
        PublishedAnswer {
            challenges: self.clone(),
            token: token.into(),
        }
    }

    pub(crate) fn get(&self, path: &str) -> Option<String> {
        let token = path.strip_prefix(PATH)?;
        let answers = self.0.read().unwrap_or_else(PoisonError::into_inner);
        answers.get(token).cloned()
    }
}

pub struct PublishedAnswer {
    challenges: Challenges,
    token: String,
}

impl Drop for PublishedAnswer {
    fn drop(&mut self) {
        let answers = &self.challenges.0;
        let mut answers = answers.write().unwrap_or_else(PoisonError::into_inner);
        answers.remove(&self.token);
    }
}
