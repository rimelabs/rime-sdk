// SPDX-License-Identifier: Apache-2.0
//! The delegations Prism handed to this client, each with one lifecycle.
//!
//! A delegation starts when Prism sends `session.delegation.created`. Prism
//! takes one answer for it, a `function_call_output` naming its ID, and ends it
//! with `session.delegation.done`:
//!
//! ```text
//! Waiting --answer acknowledged--> Answered --done--> Ended
//!    \---------------------------done-----------------/
//! ```
//!
//! A delegation can end without an answer: the expert had none, or the timeout
//! passed. Ended delegations stay known for a while, so the same answer sent
//! again is recognized and a different one is refused locally.
use crate::{Error, ErrorKind};
use std::collections::VecDeque;

/// Open delegations a session may have, and ended ones it remembers.
const LIMIT: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Prism waits for the answer.
    Waiting,
    /// Prism took an answer; `session.delegation.done` follows.
    Answered,
    /// `session.delegation.done` arrived.
    Ended,
}

struct Delegation {
    id: String,
    phase: Phase,
    /// The SHA-256 of the answer Prism acknowledged, which can arrive after the end.
    answer_digest: Option<[u8; 32]>,
}

/// Each delegation of one session, oldest first.
#[derive(Default)]
pub(super) struct Delegations {
    delegations: VecDeque<Delegation>,
}
impl Delegations {
    fn get(&self, id: &str) -> Option<&Delegation> {
        self.delegations.iter().find(|d| d.id == id)
    }
    fn get_mut(&mut self, id: &str) -> Option<&mut Delegation> {
        self.delegations.iter_mut().find(|d| d.id == id)
    }
    /// Prism handed a delegation to this client. A repeated ID changes nothing.
    pub fn start(&mut self, id: &str) -> Result<(), Error> {
        if self.get(id).is_some() {
            return Ok(());
        }
        let open = self
            .delegations
            .iter()
            .filter(|d| d.phase != Phase::Ended)
            .count();
        if open >= LIMIT {
            return Err(Error::new(
                ErrorKind::ResourceLimit,
                "too many open delegations",
            ));
        }
        self.delegations.push_back(Delegation {
            id: id.into(),
            phase: Phase::Waiting,
            answer_digest: None,
        });
        Ok(())
    }
    /// The acknowledged answer's digest, `Some(None)` before one; `None` for a
    /// delegation this session does not know or no longer remembers.
    pub fn answer_digest(&self, id: &str) -> Option<Option<[u8; 32]>> {
        self.get(id).map(|d| d.answer_digest)
    }
    /// Prism acknowledged an answer.
    pub fn answered(&mut self, id: &str, digest: [u8; 32]) {
        if let Some(delegation) = self.get_mut(id) {
            delegation.answer_digest = Some(digest);
            if delegation.phase == Phase::Waiting {
                delegation.phase = Phase::Answered;
            }
        }
    }
    /// Prism ended a delegation. An unknown ID changes nothing.
    pub fn end(&mut self, id: &str) {
        if let Some(delegation) = self.get_mut(id) {
            delegation.phase = Phase::Ended;
            self.forget_ended();
        }
    }
    /// Keep the newest ended delegations, so memory stays bounded.
    fn forget_ended(&mut self) {
        let mut surplus = self
            .delegations
            .iter()
            .filter(|d| d.phase == Phase::Ended)
            .count()
            .saturating_sub(LIMIT);
        self.delegations.retain(|d| {
            let forget = surplus > 0 && d.phase == Phase::Ended;
            if forget {
                surplus -= 1;
            }
            !forget
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_remembered_after_the_end() {
        let mut delegations = Delegations::default();
        delegations.start("call-1").unwrap();
        assert_eq!(delegations.answer_digest("call-1"), Some(None));
        delegations.end("call-1");
        delegations.answered("call-1", [7; 32]);
        assert_eq!(delegations.answer_digest("call-1"), Some(Some([7; 32])));
        assert_eq!(delegations.answer_digest("call-2"), None);
    }

    #[test]
    fn more_than_128_open_delegations_is_a_resource_limit() {
        let mut delegations = Delegations::default();
        for i in 0..LIMIT {
            delegations.start(&format!("call-{i}")).unwrap();
        }
        delegations.start("call-0").unwrap();
        let error = delegations.start("call-128").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::ResourceLimit);
        delegations.end("call-0");
        delegations.start("call-128").unwrap();
    }

    #[test]
    fn only_the_newest_128_ended_delegations_are_remembered() {
        let mut delegations = Delegations::default();
        for i in 0..=LIMIT {
            let id = format!("call-{i}");
            delegations.start(&id).unwrap();
            delegations.end(&id);
        }
        assert_eq!(delegations.answer_digest("call-0"), None);
        assert_eq!(delegations.answer_digest("call-1"), Some(None));
        assert_eq!(delegations.answer_digest("call-128"), Some(None));
    }
}
