use std::fmt;
use std::io;

/// Why a lane command stopped: what the mail can say, and what only the
/// lanes meet.
#[derive(Debug)]
pub enum Error {
    /// The command line could not be read: exit 2, shown with the
    /// command's synopsis.
    Syntax(String),
    /// A bad name, an unknown agent or a call that makes no sense here:
    /// exit 2.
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
            Error::Syntax(_) | Error::Usage(_) => 2,
            Error::Failed(_) | Error::Rpc(_) => 1,
            Error::NotDelivered(_) => 3,
            Error::NoServer => 4,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Syntax(m)
            | Error::Usage(m)
            | Error::Failed(m)
            | Error::Rpc(m)
            | Error::NotDelivered(m) => f.write_str(m),
            Error::NoServer => f.write_str("no shared Codex server for that home"),
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Failed(e.to_string())
    }
}

/// What the mailbox reports keeps its kind.
impl From<crate::error::Error> for Error {
    fn from(e: crate::error::Error) -> Self {
        match e {
            crate::error::Error::Syntax(m) => Error::Syntax(m),
            crate::error::Error::Usage(m) => Error::Usage(m),
            crate::error::Error::Failed(m) => Error::Failed(m),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;
