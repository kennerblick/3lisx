use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use crate::{caller::Caller, problem::Problem};

/// Work for the server or its backends that an account may only cause now and then.
#[derive(Default)]
pub struct Cooldowns(Mutex<HashMap<(String, String), Instant>>);

impl Cooldowns {
    /// Refused until `pause` has passed since the last time that this account did it.
    pub fn start(&self, caller: &Caller, action: &str, pause: Duration) -> Result<(), Problem> {
        self.start_at(&caller.account.name, action, pause, Instant::now())
    }

    fn start_at(
        &self,
        account: &str,
        action: &str,
        pause: Duration,
        now: Instant,
    ) -> Result<(), Problem> {
        let mut ends = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        ends.retain(|_, end| *end > now);
        let key = (account.to_owned(), action.to_owned());
        if let Some(end) = ends.get(&key) {
            // Never 0 seconds.
            let rest = *end - now + Duration::from_secs(1);
            return Err(Problem::too_many("this was done a moment ago", rest));
        }
        ends.insert(key, now + pause);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_account_and_action_has_its_own_pause() {
        let cooldowns = Cooldowns::default();
        let start = Instant::now();
        let pause = Duration::from_secs(10);
        let cases = [
            ("kim", "scan a", 0, true),
            ("kim", "scan a", 9, false),
            ("kim", "scan b", 9, true),
            ("lou", "scan a", 9, true),
            ("kim", "scan a", 10, true),
            ("kim", "scan a", 19, false),
        ];
        for (case, (account, action, after, expected)) in cases.into_iter().enumerate() {
            let now = start + Duration::from_secs(after);
            let result = cooldowns.start_at(account, action, pause, now);
            assert_eq!(result.is_ok(), expected, "case {case}");
        }
        let later = start + Duration::from_secs(60);
        assert!(cooldowns.start_at("kim", "scan a", pause, later).is_ok());
        assert_eq!(cooldowns.0.lock().unwrap().len(), 1, "old ones are kept");
    }
}
