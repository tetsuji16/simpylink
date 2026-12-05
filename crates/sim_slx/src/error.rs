//! Errors.

/// SLX errors.
#[derive(Debug, thiserror::Error)]
pub enum SlxError {
    #[error("I/O error: {0}")]
    /// File system error.
    Io(#[from] std::io::Error),
    #[error("not a valid SLX/OPC package: {0}")]
    /// The ZIP/OPC package is malformed.
    Package(String),
    #[error("XML error in {part}: {message}")]
    /// An XML part could not be parsed.
    Xml {
        /// Part name inside the package.
        part: String,
        /// Parser message.
        message: String,
    },
    #[error("unsupported SLX content: {0}")]
    /// The file uses a feature this crate cannot handle.
    Unsupported(String),
}
