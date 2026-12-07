//! Node-side links to the central server (master 11.1, 11.2): health check, the WebSocket call channel, enrolment
//! and balance-certificate refresh. Later phases add reconnection stability and history upload.
mod central_link;

pub use central_link::{enrol, refresh_balance, ChallengeSource, WsCentralLink};
