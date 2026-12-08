use logics_sso::SsoError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AuthError {
    #[error("Couldn't reach aeonlogics.dev. Check the internet and try again.")]
    Unavailable,
    #[error("aeonlogics.dev refused the sign-in. Please sign in again.")]
    Refused,
    #[error("Sign-in was cancelled in the browser.")]
    Denied,
    #[error("Sign-in was cancelled.")]
    Cancelled,
    #[error("The browser didn't finish signing in. Please try again.")]
    TimedOut,
    #[error("Couldn't open your browser.")]
    Browser,
    #[error("Couldn't start signing in. Please try again.")]
    Setup,
    #[error("aeonlogics.dev sent an answer Scan&Fill doesn't understand.")]
    Broken,
}

impl From<SsoError> for AuthError {
    fn from(error: SsoError) -> Self {
        tracing::warn!("logics: {error}");
        match error {
            SsoError::Network(_) | SsoError::Unavailable(_) => Self::Unavailable,
            SsoError::Refused(_) => Self::Refused,
            SsoError::Cancelled => Self::Denied,
            SsoError::StateMismatch | SsoError::BadCallback(_) => Self::Broken,
            SsoError::Random | SsoError::MissingEnv(_) | SsoError::BadUrl(_) => Self::Setup,
        }
    }
}
