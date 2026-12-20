use std::fmt;

/// Errors produced by discovery and by a brightness write.
#[derive(Debug, Clone)]
pub struct Error {
    message: String,
    unavailable: bool,
    dbus_name: Option<String>,
    dbus_body: Option<String>,
}

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            unavailable: false,
            dbus_name: None,
            dbus_body: None,
        }
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            unavailable: true,
            dbus_name: None,
            dbus_body: None,
        }
    }

    pub fn dbus(name: impl Into<String>, body: impl Into<String>) -> Self {
        let name = name.into();
        let body = body.into();
        let message = if body.is_empty() {
            name.clone()
        } else {
            format!("{name}: {body}")
        };
        Self {
            message,
            unavailable: false,
            dbus_name: Some(name),
            dbus_body: Some(body),
        }
    }

    pub fn is_unavailable(&self) -> bool {
        self.unavailable
    }

    pub fn dbus_name(&self) -> Option<&str> {
        self.dbus_name.as_deref()
    }

    pub fn dbus_body(&self) -> Option<&str> {
        self.dbus_body.as_deref()
    }

}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        Error::new(err.to_string())
    }
}

impl PartialEq for Error {
    fn eq(&self, other: &Self) -> bool {
        self.message == other.message && self.unavailable == other.unavailable
    }
}

impl Eq for Error {}
