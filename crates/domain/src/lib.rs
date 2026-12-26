//! Domain rules of the web application.
//!
//! [`battery`] holds the rules of the battery view (ADR 0013),
//! [`consumption`] the drives of the consumption view, [`charge`] the
//! charge sessions, and [`snapshot`] the newest value of each field of the
//! vehicle snapshot with the summaries of the last drive and the last
//! charge session (ADR 0020). [`area`] names the ends of a drive (ADR 0022). Every
//! function is pure: the caller passes the time and the stored rows in.
//! The crate reads no clock, no environment, and no file.
//!
//! The ingest image (`ingest/Dockerfile`) does not build this crate. It
//! reads only `Cargo.toml` of this crate and makes a stub target, so a
//! change of the sources does not change the ingest image.

pub mod area;
pub mod battery;
pub mod calendar;
pub mod charge;
pub mod consumption;
pub mod inspection;
pub mod journal;
pub mod pricing;
pub mod snapshot;
pub mod tad;
