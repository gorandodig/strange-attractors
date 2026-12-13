//! The application's error type: everything `main` can report.

use std::fmt;

#[derive(Debug)]
pub enum AppError {
    /// Bad command-line arguments; the message says what to fix.
    Usage(String),
    /// No usable GPU, or a GPU operation failed; the message names the step.
    Gpu(String),
    Io(std::io::Error),
    Png(png::EncodingError),
    /// eframe could not open or run the window.
    Window(eframe::Error),
    /// `--capture` could not save the window.
    Capture(String),
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(message) | Self::Gpu(message) | Self::Capture(message) => {
                f.write_str(message)
            }
            Self::Io(err) => write!(f, "I/O error: {err}"),
            Self::Png(err) => write!(f, "PNG encoding failed: {err}"),
            Self::Window(err) => write!(f, "window error: {err}"),
        }
    }
}

impl std::error::Error for AppError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::Png(err) => Some(err),
            Self::Window(err) => Some(err),
            Self::Usage(_) | Self::Gpu(_) | Self::Capture(_) => None,
        }
    }
}

impl From<std::io::Error> for AppError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<png::EncodingError> for AppError {
    fn from(err: png::EncodingError) -> Self {
        Self::Png(err)
    }
}

impl From<eframe::Error> for AppError {
    fn from(err: eframe::Error) -> Self {
        Self::Window(err)
    }
}

/// Wraps a GPU-side failure with the step that failed.
pub fn gpu(step: &str, err: impl fmt::Display) -> AppError {
    AppError::Gpu(format!("{step}: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    #[test]
    fn messages_and_sources() {
        let usage = AppError::Usage("`--frames` must be a whole number".to_owned());
        assert_eq!(usage.to_string(), "`--frames` must be a whole number");
        assert!(usage.source().is_none());

        let io = AppError::from(std::io::Error::new(std::io::ErrorKind::NotFound, "nope"));
        assert_eq!(io.to_string(), "I/O error: nope");
        assert!(io.source().is_some());

        assert_eq!(
            gpu("reading back the frame", "lost").to_string(),
            "reading back the frame: lost"
        );
    }
}
