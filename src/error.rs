use std::fmt;
use std::io;

/// Why a command stopped. Each kind has its own exit code, so a caller can
/// tell "you called it wrong" from "it could not be done".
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
}

impl Error {
    pub fn code(&self) -> u8 {
        match self {
            Error::Syntax(_) | Error::Usage(_) => 2,
            Error::Failed(_) => 1,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Syntax(m) | Error::Usage(m) | Error::Failed(m) => f.write_str(m),
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Failed(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
