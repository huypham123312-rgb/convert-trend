use std::path::PathBuf;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, VertexError>;

#[derive(Error, Debug)]
pub enum VertexError {
    #[error("I/O error at {path:?}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("Unrecognized or unsupported file format for: {0}")]
    UnrecognizedFormat(PathBuf),

    #[error("Vertex chưa hỗ trợ chuyển đổi từ {from} sang {to}. / Conversion from {from} to {to} is not supported.")]
    NoConversionRoute { from: String, to: String },

    #[error("Conversion engine missing: {0}")]
    EngineMissing(String),

    #[error("Conversion tool exceeded its processing deadline")]
    Timeout,

    #[error("Operation was cancelled by user")]
    Cancelled,

    #[error("Image processing error: {0}")]
    Image(#[from] image::ImageError),

    #[error("Converter produced invalid {format} output: {reason}")]
    InvalidOutput {
        format: crate::Format,
        reason: String,
    },

    #[error("Encoding error: {0}")]
    Encoding(String),

    #[error("Invalid conversion options: {0}")]
    InvalidOptions(String),

    #[error("Internal conversion error: {0}")]
    Internal(String),
}
