use std::fs;

/// The user that the packages create for the management.
const MANAGEMENT: &str = "elisx-admin";

/// Who may use the control socket, by the numbers of their users. The system vouches for them
/// (ADR-0047).
#[derive(Clone, Copy)]
pub struct Peers {
    pub own: u32,
    pub management: Option<u32>,
}

impl Peers {
    pub fn known() -> Self {
        let users = fs::read_to_string("/etc/passwd").unwrap_or_default();
        Self {
            own: rustix::process::geteuid().as_raw(),
            management: number_of(MANAGEMENT, &users),
        }
    }

    pub fn admit(self, user: u32) -> bool {
        user == 0 || self.may_name_users(user)
    }

    /// Whether to believe this user who wants a change. Only the management knows that.
    pub fn may_name_users(self, user: u32) -> bool {
        user == self.own || Some(user) == self.management
    }
}

/// Looks for a user in the format of `/etc/passwd`.
fn number_of(name: &str, users: &str) -> Option<u32> {
    let mut lines = users.lines().map(|line| line.split(':'));
    let mut user = lines.find_map(|mut fields| (fields.next() == Some(name)).then_some(fields))?;
    user.nth(1)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_three_users_are_admitted() {
        let peers = Peers {
            own: 101,
            management: Some(102),
        };
        assert_eq!(
            [0, 101, 102, 103].map(|user| peers.admit(user)),
            [true, true, true, false]
        );
        let named = [0, 101, 102, 103].map(|user| peers.may_name_users(user));
        assert_eq!(named, [false, true, true, false]);
        let alone = Peers {
            management: None,
            ..peers
        };
        assert!(!alone.admit(102));
    }

    #[test]
    fn users_are_found_by_their_whole_name() {
        let users = "root:x:0:0:root:/root:/bin/sh\n\
                     my-elisx-admin:x:1:1::/:/bin/false\n\
                     elisx-admin2:x:2:2::/:/bin/false\n\
                     elisx-admin:x:998:997:3lisx management:/:/bin/false\n";
        assert_eq!(number_of(MANAGEMENT, users), Some(998));
        assert_eq!(number_of("elisx", users), None);
        assert_eq!(number_of(MANAGEMENT, "elisx-admin:x:many:1"), None);
    }
}
