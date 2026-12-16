//! Short-lived, one-use capabilities. QR data can approve a request,
//! but never claim it. Only the original browser gets the `HttpOnly` claim cookie.
use std::time::Duration;

use passki::{AuthenticationState, RegistrationState};
use subtle::ConstantTimeEq;
use tokio::time::Instant;

use super::{Challenge, Pair, Step};
use crate::auth::clock::Now;
use crate::auth::ledger::{Key, Result};
use crate::auth::throttle::{Bucket, ThrottleLimits};
use crate::auth::token::SessionToken;
use crate::problem::ProblemCode;

pub(super) const DENIED: ProblemCode = ProblemCode::InvalidCredentials;
const BUSY: ProblemCode = ProblemCode::LoginThrottled;
const INTERNAL: ProblemCode = ProblemCode::InternalError;
const LIFETIME: Duration = Duration::from_mins(2);
const RESET_LIFETIME: Duration = Duration::from_mins(15);
const MAX_PENDING: usize = 32;

pub(super) fn secret() -> Result<SessionToken> {
    SessionToken::generate().map_err(|_| INTERNAL)
}

pub(super) enum Permit {
    Recovery([u8; 32]),
    Session([u8; 32]),
}

pub(super) enum Purpose {
    SignIn,
    Approve(SessionToken),
    Add { session: [u8; 32], name: String },
    Remove { session: [u8; 32], id: String },
    Confirm { permit: Permit, key: Box<Key> },
}

pub(super) enum Proof {
    Assertion(AuthenticationState, Purpose),
    Creation {
        state: RegistrationState,
        permit: Permit,
        name: String,
        owner: Vec<u8>,
    },
}

struct Attempt {
    ticket: SessionToken,
    until: Instant,
    generation: u64,
    proof: Proof,
}

struct Pairing {
    scan: SessionToken,
    claim: SessionToken,
    number: String,
    until: Instant,
    approved: Option<u64>,
}

pub(super) struct Pending {
    attempts: Vec<Attempt>,
    pairs: Vec<Pairing>,
    recovery: Option<([u8; 32], Instant)>,
    attempts_limit: Bucket,
    pairs_limit: Bucket,
}

impl Pending {
    pub fn new(now: Now) -> Self {
        let limits = ThrottleLimits {
            capacity: 16,
            refill: Duration::from_secs(3),
        };
        Self {
            attempts: vec![],
            pairs: vec![],
            recovery: None,
            attempts_limit: Bucket::new(limits, now.mono),
            pairs_limit: Bucket::new(limits, now.mono),
        }
    }

    pub fn arm(&mut self, digest: [u8; 32], now: Now) {
        self.recovery = Some((digest, now.mono + RESET_LIFETIME));
    }

    pub fn valid(&self, digest: &[u8; 32], now: Now) -> bool {
        self.recovery
            .as_ref()
            .is_some_and(|(active, until)| now.mono < *until && bool::from(active.ct_eq(digest)))
    }

    pub fn consume(&mut self, digest: &[u8; 32], now: Now) -> Result<()> {
        if !self.valid(digest, now) {
            return Err(DENIED);
        }
        self.recovery = None;
        Ok(())
    }

    pub fn admit(&mut self, now: Now) -> Result<()> {
        self.attempts_limit.take(now.mono).map_err(|_| BUSY)
    }

    pub fn challenge(
        &mut self,
        proof: Proof,
        options: String,
        number: Option<String>,
        generation: u64,
        now: Now,
    ) -> Result<Challenge> {
        self.attempts.retain(|a| a.until > now.mono);
        if self.attempts.len() >= MAX_PENDING {
            return Err(BUSY);
        }
        let ticket = secret()?;
        let step = match &proof {
            Proof::Assertion(_, Purpose::Confirm { .. }) => Step::Confirm,
            Proof::Assertion(..) => Step::Authenticate,
            Proof::Creation { .. } => Step::Register,
        };
        let response = Challenge {
            ticket: ticket.to_hex(),
            options,
            number,
            step,
        };
        self.attempts.push(Attempt {
            ticket,
            until: now.mono + LIFETIME,
            generation,
            proof,
        });
        Ok(response)
    }

    // Consume on *every* finish attempt, including a rejected signature.
    pub fn take(&mut self, ticket: &str, now: Now) -> Result<(Proof, u64)> {
        let secret = SessionToken::from_hex(ticket).ok_or(DENIED)?;
        let index = self
            .attempts
            .iter()
            .position(|a| bool::from(a.ticket.ct_eq(&secret)))
            .ok_or(DENIED)?;
        let attempt = self.attempts.swap_remove(index);
        if now.mono >= attempt.until {
            return Err(DENIED);
        }
        Ok((attempt.proof, attempt.generation))
    }

    pub fn pair(&mut self, now: Now) -> Result<(Pair, SessionToken)> {
        self.pairs.retain(|p| p.until > now.mono);
        self.pairs_limit.take(now.mono).map_err(|_| BUSY)?;
        if self.pairs.len() >= MAX_PENDING {
            return Err(BUSY);
        }
        let scan = secret()?;
        let claim = secret()?;
        let mut bytes = [0; 4];
        getrandom::fill(&mut bytes).map_err(|_| INTERNAL)?;
        let number = format!("{:04}", u32::from_ne_bytes(bytes) % 10_000);
        let pair = Pair {
            scan: scan.to_hex(),
            number: number.clone(),
        };
        self.pairs.push(Pairing {
            scan,
            claim: claim.clone(),
            number,
            until: now.mono + LIFETIME,
            approved: None,
        });
        Ok((pair, claim))
    }

    fn waiting(&mut self, scan: &SessionToken, now: Now) -> Result<&mut Pairing> {
        self.pairs
            .iter_mut()
            .find(|p| p.approved.is_none() && p.until > now.mono && bool::from(p.scan.ct_eq(scan)))
            .ok_or(DENIED)
    }

    pub fn number(&mut self, scan: &SessionToken, now: Now) -> Result<String> {
        Ok(self.waiting(scan, now)?.number.clone())
    }

    pub fn approve(&mut self, scan: &SessionToken, generation: u64, now: Now) -> Result<()> {
        self.waiting(scan, now)?.approved = Some(generation);
        Ok(())
    }

    pub fn claim(&mut self, scan: &str, claim: &SessionToken, now: Now) -> Result<Option<u64>> {
        let scan = SessionToken::from_hex(scan).ok_or(DENIED)?;
        let index = self
            .pairs
            .iter()
            .position(|p| bool::from(p.claim.ct_eq(claim) & p.scan.ct_eq(&scan)))
            .ok_or(DENIED)?;
        let pair = self.pairs.get(index).ok_or(DENIED)?;
        if pair.until <= now.mono {
            return Err(DENIED);
        }
        if pair.approved.is_none() {
            return Ok(None);
        }
        Ok(self.pairs.swap_remove(index).approved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::clock::{Clock, SystemClock};

    #[tokio::test(start_paused = true)]
    async fn only_the_claimant_can_redeem_once_before_the_deadline() {
        let now = SystemClock.now();
        let mut pending = Pending::new(now);
        let (pair, claim) = pending.pair(now).unwrap();
        assert_eq!(pair.number.len(), 4);
        let scan = SessionToken::from_hex(&pair.scan).unwrap();
        assert_eq!(pending.number(&scan, now).unwrap(), pair.number);
        assert_eq!(pending.claim(&pair.scan, &claim, now), Ok(None));
        pending.approve(&scan, 9, now).unwrap();
        assert_eq!(pending.approve(&scan, 9, now), Err(DENIED));
        assert_eq!(pending.claim(&pair.scan, &scan, now), Err(DENIED));
        assert_eq!(pending.claim(&pair.scan, &claim, now), Ok(Some(9)));
        assert_eq!(pending.claim(&pair.scan, &claim, now), Err(DENIED));
        let (pair, claim) = pending.pair(now).unwrap();
        let scan = SessionToken::from_hex(&pair.scan).unwrap();
        pending.approve(&scan, 1, now).unwrap();
        tokio::time::advance(Duration::from_mins(2)).await;
        assert_eq!(
            pending.claim(&pair.scan, &claim, SystemClock.now()),
            Err(DENIED)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn issuing_a_code_replaces_the_old_one_and_expiry_is_exact() {
        let now = SystemClock.now();
        let mut pending = Pending::new(now);
        assert!(!pending.valid(&[0; 32], now));
        pending.arm([1; 32], now);
        pending.arm([2; 32], now);
        assert!(!pending.valid(&[1; 32], now));
        pending.consume(&[2; 32], now).unwrap();
        assert!(!pending.valid(&[2; 32], now));
        pending.arm([3; 32], now);
        tokio::time::advance(Duration::from_mins(15)).await;
        assert!(!pending.valid(&[3; 32], SystemClock.now()));
    }
}
