//! Only `finish` and `poll` issue a session. An approval gives the
//! phone no new session and cannot return the other tab's claim token.
use axum::Json;
use axum::extract::{State as Extract, rejection::JsonRejection};
use axum::http::{HeaderMap, StatusCode, header::SET_COOKIE};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use super::pending::{DENIED, Permit, Purpose};
use super::{Outcome, check_name, session};
use crate::app::AppState;
use crate::auth::clock::Now;
use crate::auth::store::Created;
use crate::auth::token::SessionToken;
use crate::auth::{Session, State, cookie, issue};
use crate::problem::{Problem, ProblemCode};

pub(in crate::auth) fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(pair))
        .routes(routes!(poll))
        .routes(routes!(start))
        .routes(routes!(finish))
        .routes(routes!(recover))
        .routes(routes!(register))
        .routes(routes!(keys))
        .routes(routes!(manage))
        .routes(routes!(end_all))
}

type Input<T> = Result<Json<T>, JsonRejection>;
type Reply<T> = Result<T, Problem>;

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct Empty {}

#[derive(Serialize, ToSchema)]
struct LoginOptions {
    password_enabled: bool,
    setup_available: bool,
    #[schema(required = true)]
    pair: Option<Pair>,
}

#[derive(Serialize, ToSchema)]
pub(super) struct Pair {
    /// This ID alone goes in the QR fragment.
    #[schema(pattern = "^[a-f0-9]{64}$")]
    pub scan: String,
    #[schema(pattern = "^[0-9]{4}$")]
    pub number: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct Claim {
    #[schema(pattern = "^[a-f0-9]{64}$")]
    scan: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct Start {
    /// Omit for local login. An approval can only authorize this QR.
    #[schema(pattern = "^[a-f0-9]{64}$")]
    scan: Option<String>,
}

#[derive(Deserialize, ToSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Manage {
    Add { name: String },
    Remove { id: String },
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct Recovery {
    #[schema(pattern = "^[a-f0-9]{64}$")]
    code: String,
    #[schema(min_length = 1, max_length = 40)]
    name: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum Step {
    Authenticate,
    Register,
    Confirm,
}

#[derive(Serialize, ToSchema)]
pub(super) struct Challenge {
    pub step: Step,
    #[schema(pattern = "^[a-f0-9]{64}$")]
    pub ticket: String,
    /// Browser WebAuthn JSON, decoded by `PublicKeyCredential`.
    #[schema(min_length = 2)]
    pub options: String,
    #[schema(required = true)]
    pub number: Option<String>,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Answer {
    #[schema(pattern = "^[a-f0-9]{64}$")]
    pub ticket: String,
    /// JSON serialization of a `PublicKeyCredential`. The server verifies
    /// the expected ceremony, origin, RP, user verification and challenge.
    #[schema(min_length = 2)]
    pub credential: String,
}

#[derive(Serialize, ToSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
enum PasskeyResult {
    Waiting,
    SignedIn { session: Session },
    Approved,
    Create { challenge: Challenge },
    Added,
    Revoked,
}

#[derive(Serialize, ToSchema)]
struct KeyInfo {
    id: String,
    name: String,
}

#[derive(Serialize, ToSchema)]
struct Security {
    enabled: bool,
    keys: Vec<KeyInfo>,
}

fn login((created, now): (Created, Now)) -> Response {
    let session = Session::from_deadlines(created.deadlines, now);
    let mut response = Json(PasskeyResult::SignedIn { session }).into_response();
    response.headers_mut().insert(
        SET_COOKIE,
        cookie::set_cookie(&created.token, created.deadlines.max_age_seconds(now.mono)),
    );
    response
}

fn clear(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(SET_COOKIE, cookie::clear_cookie());
    response
}

#[utoipa::path(
    post, path = "/pair", operation_id = "createPair", tag = "session",
    request_body(content = Empty, content_type = "application/json"),
    responses(
        (status = 200, description = "Login choices. A QR response sets a private two-minute claim cookie.", body = LoginOptions, headers(("Set-Cookie" = String, description = "The QR claim cookie."))),
        (status = 413, description = "Request too large.", body = Problem, content_type = "application/problem+json"),
        (status = 415, description = "Expected a JSON body.", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "Passkeys are not configured.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests.", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "Internal failure.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "Service unavailable.", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn pair(Extract(auth): Extract<State>, input: Input<Empty>) -> Reply<Response> {
    let Json(Empty {}) = input?;
    let ready = auth
        .0
        .ledger
        .read(auth.0.clock.as_ref(), |book| !book.keys.is_empty())
        .await?;
    let password_enabled = auth.0.verifier.is_some();
    if !ready {
        return Ok(Json(LoginOptions {
            password_enabled,
            setup_available: auth.0.passkeys.is_some(),
            pair: None,
        })
        .into_response());
    }
    let (pair, claim) = auth.service()?.pending().pair(auth.now())?;
    let mut response = Json(LoginOptions {
        password_enabled,
        setup_available: false,
        pair: Some(pair),
    })
    .into_response();
    response.headers_mut().insert(
        SET_COOKIE,
        cookie::pair(&claim).ok_or(ProblemCode::InternalError)?,
    );
    Ok(response)
}

#[utoipa::path(
    post, path = "/pair/poll", operation_id = "pollPair", tag = "session",
    request_body(content = Claim, content_type = "application/json"),
    responses(
        (status = 200, description = "The next step. Only signed_in starts a session.", body = PasskeyResult, headers(("Set-Cookie" = String, description = "Session creation or removal."))),
        (status = 413, description = "Request too large.", body = Problem, content_type = "application/problem+json"),
        (status = 415, description = "Expected a JSON body.", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "Passkeys are not configured.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests.", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "Internal failure.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "Service unavailable.", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn poll(
    Extract(auth): Extract<State>,
    headers: HeaderMap,
    input: Input<Claim>,
) -> Reply<Response> {
    let Json(input) = input?;
    let claim = cookie::claim(&headers).ok_or(DENIED)?;
    let approved = auth
        .service()?
        .pending()
        .claim(&input.scan, &claim, auth.now())?;
    let Some(generation) = approved else {
        return Ok(Json(PasskeyResult::Waiting).into_response());
    };
    let created = auth
        .0
        .ledger
        .change(auth.0.clock.as_ref(), |book, now| {
            if book.generation != generation {
                return Err(DENIED);
            }
            issue(book, &headers, now)
        })
        .await?;
    Ok(login(created))
}

#[utoipa::path(
    post, path = "/passkey/start", operation_id = "startPasskey", tag = "session",
    request_body(content = Start, content_type = "application/json"),
    responses(
        (status = 200, description = "Operation completed.", body = Challenge),
        (status = 413, description = "Request too large.", body = Problem, content_type = "application/problem+json"),
        (status = 415, description = "Expected a JSON body.", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "Passkeys are not configured.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests.", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "Internal failure.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "Service unavailable.", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn start(Extract(auth): Extract<State>, input: Input<Start>) -> Reply<Json<Challenge>> {
    let Json(input) = input?;
    let service = auth.service()?;
    service.pending().admit(auth.now())?;
    let purpose = match input.scan {
        None => Purpose::SignIn,
        Some(scan) => Purpose::Approve(SessionToken::from_hex(&scan).ok_or(DENIED)?),
    };
    let generation = auth
        .0
        .ledger
        .read(auth.0.clock.as_ref(), |book| book.generation)
        .await?;
    Ok(Json(service.assertion(purpose, generation, auth.now())?))
}

#[utoipa::path(
    post, path = "/passkey/finish", operation_id = "finishPasskey", tag = "session",
    request_body(content = Answer, content_type = "application/json"),
    responses(
        (status = 200, description = "The next step. Only signed_in starts a session.", body = PasskeyResult, headers(("Set-Cookie" = String, description = "Session creation or removal."))),
        (status = 413, description = "Request too large.", body = Problem, content_type = "application/problem+json"),
        (status = 415, description = "Expected a JSON body.", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "Passkeys are not configured.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests.", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "Internal failure.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "Service unavailable.", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn finish(
    Extract(auth): Extract<State>,
    headers: HeaderMap,
    input: Input<Answer>,
) -> Reply<Response> {
    let Json(input) = input?;
    let service = auth.service()?;
    let outcome = auth
        .0
        .ledger
        .change(auth.0.clock.as_ref(), |book, now| {
            service.finish(book, &headers, &input, now)
        })
        .await?;
    Ok(match outcome {
        Outcome::Login(created) => login(created),
        Outcome::Approve(scan, generation) => {
            service.pending().approve(&scan, generation, auth.now())?;
            Json(PasskeyResult::Approved).into_response()
        }
        Outcome::Create(challenge) => Json(PasskeyResult::Create { challenge }).into_response(),
        Outcome::Added => Json(PasskeyResult::Added).into_response(),
        Outcome::Revoked => clear(Json(PasskeyResult::Revoked).into_response()),
    })
}

#[utoipa::path(
    post, path = "/passkey/recover", operation_id = "recoverPasskey", tag = "session",
    request_body(content = Recovery, content_type = "application/json"),
    responses(
        (status = 200, description = "Operation completed.", body = Challenge),
        (status = 413, description = "Request too large.", body = Problem, content_type = "application/problem+json"),
        (status = 415, description = "Expected a JSON body.", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "Passkeys are not configured.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests.", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "Internal failure.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "Service unavailable.", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn recover(Extract(auth): Extract<State>, input: Input<Recovery>) -> Reply<Json<Challenge>> {
    let Json(input) = input?;
    let service = auth.service()?;
    let code = SessionToken::from_hex(&input.code).ok_or(DENIED)?.digest();
    service.pending().admit(auth.now())?;
    if !service.pending().valid(&code, auth.now()) {
        return Err(DENIED.into());
    }
    let next = auth
        .0
        .ledger
        .read(auth.0.clock.as_ref(), |book| {
            service.creation(book, input.name, Permit::Recovery(code), auth.now())
        })
        .await??;
    Ok(Json(next))
}

#[utoipa::path(
    post, path = "/passkey/register", operation_id = "registerPasskey", tag = "session",
    request_body(content = Answer, content_type = "application/json"),
    responses(
        (status = 200, description = "Operation completed.", body = Challenge),
        (status = 413, description = "Request too large.", body = Problem, content_type = "application/problem+json"),
        (status = 415, description = "Expected a JSON body.", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "Passkeys are not configured.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests.", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "Internal failure.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "Service unavailable.", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn register(
    Extract(auth): Extract<State>,
    headers: HeaderMap,
    input: Input<Answer>,
) -> Reply<Json<Challenge>> {
    let Json(input) = input?;
    let service = auth.service()?;
    let next = auth
        .0
        .ledger
        .read(auth.0.clock.as_ref(), |book| {
            service.register(book, &headers, &input, auth.now())
        })
        .await??;
    Ok(Json(next))
}

#[utoipa::path(
    get, path = "/security", operation_id = "getSecurity", tag = "session",
    responses(
        (status = 200, description = "Operation completed.", body = Security),
        (status = 500, description = "Internal failure.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "Service unavailable.", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn keys(Extract(auth): Extract<State>) -> Reply<Json<Security>> {
    let keys = auth
        .0
        .ledger
        .read(auth.0.clock.as_ref(), |book| {
            book.keys
                .iter()
                .map(|k| KeyInfo {
                    id: k.id.clone(),
                    name: k.name.clone(),
                })
                .collect()
        })
        .await?;
    Ok(Json(Security {
        enabled: auth.0.passkeys.is_some(),
        keys,
    }))
}

#[utoipa::path(
    post, path = "/security/start", operation_id = "managePasskey", tag = "session",
    request_body(content = Manage, content_type = "application/json"),
    responses(
        (status = 200, description = "Operation completed.", body = Challenge),
        (status = 413, description = "Request too large.", body = Problem, content_type = "application/problem+json"),
        (status = 415, description = "Expected a JSON body.", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "Passkeys are not configured.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests.", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "Internal failure.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "Service unavailable.", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn manage(
    Extract(auth): Extract<State>,
    headers: HeaderMap,
    input: Input<Manage>,
) -> Reply<Json<Challenge>> {
    let Json(input) = input?;
    let service = auth.service()?;
    service.pending().admit(auth.now())?;
    let challenge = auth
        .0
        .ledger
        .read(auth.0.clock.as_ref(), |book| {
            let now = auth.now();
            let session = session(book, &headers, now)?;
            let purpose = match input {
                Manage::Add { name } => {
                    check_name(&name)?;
                    Purpose::Add { session, name }
                }
                Manage::Remove { id } => {
                    if book.keys.len() <= 1 || !book.keys.iter().any(|k| k.id == id) {
                        return Err(ProblemCode::InvalidRequest);
                    }
                    Purpose::Remove { session, id }
                }
            };
            service.assertion(purpose, book.generation, now)
        })
        .await??;
    Ok(Json(challenge))
}

#[utoipa::path(
    delete, path = "/security/sessions", operation_id = "logoutEverywhere", tag = "session",
    responses(
        (status = 204, description = "All browser sessions ended."),
        (status = 500, description = "Internal failure.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "Service unavailable.", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn end_all(Extract(auth): Extract<State>, headers: HeaderMap) -> Reply<Response> {
    auth.0
        .ledger
        .change(auth.0.clock.as_ref(), |book, now| {
            session(book, &headers, now)?;
            book.invalidate();
            Ok(())
        })
        .await?;
    Ok(clear(StatusCode::NO_CONTENT.into_response()))
}
