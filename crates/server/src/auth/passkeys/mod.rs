//! All credentials belong to the same owner. No endpoint picks an account
//! from client input. The server binds each challenge to one action and
//! checks that action again at the point where it commits.
mod api;
mod pending;

use std::sync::{Mutex, MutexGuard, PoisonError};

use axum::http::HeaderMap;
use passki::{
    AuthenticationCredential, AuthenticationOptions, Passki, RegistrationCredential,
    RegistrationOptions, ResidentKeyRequirement, UserVerificationRequirement,
};
use serde::Serialize;

use super::clock::Now;
use super::ledger::{Book, Key, MAX_KEYS, Result};
use super::origin::PublicOrigin;
use super::token::SessionToken;
use super::{State, cookie};
use crate::problem::ProblemCode;
pub(super) use api::router;
use api::{Challenge, Pair, Step};
use pending::{DENIED, Pending, Permit, Proof, Purpose, secret};

const INVALID: ProblemCode = ProblemCode::InvalidRequest;
const INTERNAL: ProblemCode = ProblemCode::InternalError;

pub(super) struct Service {
    rp: Passki,
    pending: Mutex<Pending>,
}

impl Service {
    pub fn new(origin: &PublicOrigin, now: Now) -> Self {
        // PublicOrigin has already rejected paths, userinfo, and non-HTTPS.
        let host = origin.as_str().trim_start_matches("https://");
        let domain = host.split_once(':').map_or(host, |(domain, _)| domain);
        Self {
            rp: Passki::new(domain, &[origin.as_str()], "Telemetry"),
            pending: Mutex::new(Pending::new(now)),
        }
    }

    fn pending(&self) -> MutexGuard<'_, Pending> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn arm(&self, digest: [u8; 32], now: Now) {
        self.pending().arm(digest, now);
    }

    #[cfg(test)]
    pub fn accepts(&self, code: &str, now: Now) -> bool {
        SessionToken::from_hex(code).is_some_and(|token| self.pending().valid(&token.digest(), now))
    }

    #[cfg(feature = "test-server")]
    pub fn reset(&self, now: Now) {
        *self.pending() = Pending::new(now);
    }

    fn assertion(&self, purpose: Purpose, generation: u64, now: Now) -> Result<Challenge> {
        let number = match &purpose {
            Purpose::Approve(scan) => Some(self.pending().number(scan, now)?),
            _ => None,
        };
        // Discoverable login keeps credential IDs out of anonymous replies.
        // Confirming a just-created key requires that exact credential.
        let allowed = match &purpose {
            Purpose::Confirm { key, .. } => std::slice::from_ref(&key.passkey),
            _ => &[],
        };
        let mut options = AuthenticationOptions::default();
        options.user_verification = UserVerificationRequirement::Required;
        options.timeout = 120_000;
        let (challenge, state) = self
            .rp
            .start_passkey_authentication(allowed, options)
            .map_err(|_| INTERNAL)?;
        self.pending().challenge(
            Proof::Assertion(state, purpose),
            encode(&challenge)?,
            number,
            generation,
            now,
        )
    }

    fn creation(&self, book: &Book, name: String, permit: Permit, now: Now) -> Result<Challenge> {
        check_name(&name)?;
        let mut options = RegistrationOptions::default();
        options.user_verification = UserVerificationRequirement::Required;
        options.resident_key = ResidentKeyRequirement::Required;
        options.timeout = 120_000;
        let existing: Vec<_> = book.keys.iter().map(|key| key.passkey.clone()).collect();
        let owner = match &permit {
            Permit::Session(_) => {
                if book.keys.len() >= MAX_KEYS || book.keys.iter().any(|key| key.name == name) {
                    return Err(INVALID);
                }
                options.exclude_credentials = Some(&existing);
                book.keys.first().ok_or(DENIED)?.owner.clone()
            }
            Permit::Recovery(_) => secret()?.digest().to_vec(),
        };
        let (challenge, state) = self
            .rp
            .start_passkey_registration(&owner, "owner", "Telemetry", options)
            .map_err(|_| INTERNAL)?;
        let proof = Proof::Creation {
            state,
            permit,
            name,
            owner,
        };
        self.pending()
            .challenge(proof, encode(&challenge)?, None, book.generation, now)
    }

    fn register(
        &self,
        book: &Book,
        headers: &HeaderMap,
        input: &api::Answer,
        now: Now,
    ) -> Result<Challenge> {
        let (proof, generation) = self.pending().take(&input.ticket, now)?;
        let Proof::Creation {
            state,
            permit,
            name,
            owner,
        } = proof
        else {
            return Err(DENIED);
        };
        if generation != book.generation {
            return Err(DENIED);
        }
        self.check_permit(&permit, book, headers, now)?;
        let credential: RegistrationCredential =
            serde_json::from_str(&input.credential).map_err(|_| INVALID)?;
        let passkey = self
            .rp
            .finish_passkey_registration(&credential, &state)
            .map_err(|_| DENIED)?;
        if book
            .keys
            .iter()
            .any(|k| k.passkey.credential_id == passkey.credential_id)
        {
            return Err(DENIED);
        }
        let key = Box::new(Key {
            id: secret()?.to_hex(),
            name,
            owner,
            passkey,
        });
        self.assertion(Purpose::Confirm { permit, key }, generation, now)
    }

    fn check_permit(
        &self,
        permit: &Permit,
        book: &Book,
        headers: &HeaderMap,
        now: Now,
    ) -> Result<()> {
        match permit {
            Permit::Recovery(digest) if self.pending().valid(digest, now) => Ok(()),
            Permit::Session(digest) if session(book, headers, now)? == *digest => Ok(()),
            _ => Err(DENIED),
        }
    }

    fn verify(
        &self,
        credential: &AuthenticationCredential,
        state: &passki::AuthenticationState,
        key: &mut Key,
    ) -> Result<()> {
        let result = self
            .rp
            .finish_passkey_authentication(credential, state, &key.passkey)
            .map_err(|_| DENIED)?;
        if !result.user_verified
            || result.credential_id != key.passkey.credential_id
            || result
                .user_handle
                .as_ref()
                .is_some_and(|handle| handle != &key.owner)
            || (state.allowed_credentials.is_empty() && result.user_handle.is_none())
        {
            return Err(DENIED);
        }
        key.passkey.counter = result.counter;
        key.passkey.bs = result.bs;
        Ok(())
    }

    // Verify against the current credential, even if it changed after
    // options were issued. Write counters and issue a session together.
    fn finish(
        &self,
        book: &mut Book,
        headers: &HeaderMap,
        input: &api::Answer,
        now: Now,
    ) -> Result<Outcome> {
        let (proof, generation) = self.pending().take(&input.ticket, now)?;
        let Proof::Assertion(state, purpose) = proof else {
            return Err(DENIED);
        };
        if generation != book.generation {
            return Err(DENIED);
        }
        let credential: AuthenticationCredential =
            serde_json::from_str(&input.credential).map_err(|_| INVALID)?;
        if let Purpose::Confirm { permit, mut key } = purpose {
            self.check_permit(&permit, book, headers, now)?;
            self.verify(&credential, &state, &mut key)?;
            return self.commit_key(book, &permit, *key, now);
        }
        let id = Passki::base64_decode(&credential.raw_id).map_err(|_| DENIED)?;
        let key = book
            .keys
            .iter_mut()
            .find(|k| k.passkey.credential_id == id)
            .ok_or(DENIED)?;
        self.verify(&credential, &state, key)?;
        match purpose {
            Purpose::SignIn => Ok(Outcome::Login(super::issue(book, headers, now)?)),
            Purpose::Approve(scan) => {
                // Publication follows the durable credential update, never
                // the other way round. The claim also checks the generation.
                self.pending().number(&scan, now)?;
                Ok(Outcome::Approve(scan, generation))
            }
            Purpose::Remove {
                session: expected,
                id,
            } => {
                if session(book, headers, now)? != expected {
                    return Err(DENIED);
                }
                if book.keys.len() <= 1 {
                    return Err(INVALID);
                }
                let index = book.keys.iter().position(|k| k.id == id).ok_or(INVALID)?;
                book.keys.remove(index);
                book.invalidate();
                Ok(Outcome::Revoked)
            }
            Purpose::Add {
                session: expected,
                name,
            } => {
                if session(book, headers, now)? != expected {
                    return Err(DENIED);
                }
                Ok(Outcome::Create(self.creation(
                    book,
                    name,
                    Permit::Session(expected),
                    now,
                )?))
            }
            Purpose::Confirm { .. } => Err(DENIED),
        }
    }

    fn commit_key(&self, book: &mut Book, permit: &Permit, key: Key, now: Now) -> Result<Outcome> {
        match permit {
            Permit::Recovery(digest) => {
                self.pending().consume(digest, now)?;
                book.keys.clear();
                book.invalidate();
                book.keys.push(key);
                Ok(Outcome::Revoked)
            }
            Permit::Session(_) => {
                if book.keys.len() >= MAX_KEYS
                    || book.keys.iter().any(|k| {
                        k.name == key.name || k.passkey.credential_id == key.passkey.credential_id
                    })
                {
                    return Err(INVALID);
                }
                book.keys.push(key);
                Ok(Outcome::Added)
            }
        }
    }
}

enum Outcome {
    Login((super::store::Created, Now)),
    Approve(SessionToken, u64),
    Create(Challenge),
    Added,
    Revoked,
}

fn session(book: &Book, headers: &HeaderMap, now: Now) -> Result<[u8; 32]> {
    let presented = cookie::presented(headers);
    let token = presented.token().ok_or(DENIED)?;
    book.sessions.active(token, now).ok_or(DENIED)?;
    Ok(token.digest())
}

fn encode(value: &impl Serialize) -> Result<String> {
    serde_json::to_string(value).map_err(|_| INTERNAL)
}

fn check_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.trim() != name
        || name.chars().count() > 40
        || name.chars().any(char::is_control)
    {
        return Err(INVALID);
    }
    Ok(())
}

impl State {
    fn service(&self) -> Result<&Service> {
        self.0.passkeys.as_ref().ok_or(ProblemCode::NotFound)
    }
}
