use std::fmt;

#[derive(Debug)]
pub struct HubdError(pub String);

impl HubdError {
    pub fn msg(s: impl Into<String>) -> Self {
        Self(s.into())
    }
}

impl fmt::Display for HubdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for HubdError {}

impl From<std::io::Error> for HubdError {
    fn from(e: std::io::Error) -> Self {
        Self(e.to_string())
    }
}

impl From<serde_json::Error> for HubdError {
    fn from(e: serde_json::Error) -> Self {
        Self(e.to_string())
    }
}

impl From<toren_hubd_wm::WmError> for HubdError {
    fn from(e: toren_hubd_wm::WmError) -> Self {
        Self(e.to_string())
    }
}

impl From<toml::ser::Error> for HubdError {
    fn from(e: toml::ser::Error) -> Self {
        Self(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, HubdError>;

pub fn err(s: impl Into<String>) -> HubdError {
    HubdError::msg(s)
}
