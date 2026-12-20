use std::fmt;

/// Errors returned by the Hub window-manager backend.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WmError {
    /// No compositor provider is available.
    NoProvider,
    /// The compositor is present but cannot perform the action.
    Unsupported(String),
    /// Any other failure, with a user-facing message.
    Message(String),
}

impl WmError {
    pub fn msg(s: impl Into<String>) -> Self {
        Self::Message(s.into())
    }
}

impl fmt::Display for WmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoProvider => f.write_str("no window manager provider available"),
            Self::Unsupported(a) => write!(f, "window manager does not support this action: {a}"),
            Self::Message(s) => f.write_str(s),
        }
    }
}

impl std::error::Error for WmError {}

impl From<std::io::Error> for WmError {
    fn from(e: std::io::Error) -> Self {
        Self::Message(e.to_string())
    }
}

impl From<serde_json::Error> for WmError {
    fn from(e: serde_json::Error) -> Self {
        Self::Message(e.to_string())
    }
}

pub type WmResult<T> = Result<T, WmError>;

pub const ERR_NO_PROVIDER: &str = "no window manager provider available";
pub const ERR_UNSUPPORTED: &str = "window manager does not support this action";
