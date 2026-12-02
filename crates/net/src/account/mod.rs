//! The NOEXP account API of this build's gateway (ACCT-01): OAuth sign-in and its loopback
//! callback listener. Sign-in state and storage live in `app`; this module only speaks HTTP.
mod bootstrap;
mod callback;
mod client_api;
mod oauth;
mod origin;

pub use callback::{sign_in_wait, CallbackListener, CallbackOutcome, CallbackPage};
pub use oauth::{new_state, AccountClient, OAuthEndpoints, Pkce, RefreshFailure, TokenSet};
pub use origin::GatewayOrigin;
