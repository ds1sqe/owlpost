use std::fmt;
use std::io;

/// Why a command stopped. Each kind has its own exit code, so a caller can
/// tell "you called it wrong" from "it could not be done".
#[derive(Debug)]
pub enum Error {
    /// Bad arguments, a bad name or an unknown agent: exit 2.
    Usage(String),
    /// The command could not do its work: exit 1.
    Failed(String),
    /// The Codex server refused a request: exit 1.
    Rpc(String),
    /// Mail is saved, but no wake-up reached the recipient: exit 3.
    NotDelivered(String),
    /// No shared Codex server runs for that home: exit 4.
    NoServer,
}

impl Error {
    pub fn code(&self) -> u8 {
        match self {
            Error::Usage(_) => 2,
            Error::Failed(_) | Error::Rpc(_) => 1,
            Error::NotDelivered(_) => 3,
            Error::NoServer => 4,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Usage(m) | Error::Failed(m) | Error::Rpc(m) | Error::NotDelivered(m) => {
                f.write_str(m)
            }
            Error::NoServer => f.write_str("no shared Codex server for that home"),
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Failed(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
