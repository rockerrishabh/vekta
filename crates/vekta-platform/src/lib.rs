//! Platform abstraction traits for file dialogs, autosave/crash recovery,
//! secret storage (`keyring` on desktop, session/encrypted storage on Web),
//! font discovery, and HTTP transport (`ADR-0005`, `ADR-0008`).

use thiserror::Error;

/// Platform service errors.
#[derive(Debug, Error)]
pub enum PlatformError {
    /// Operation is unsupported on the current target platform.
    #[error("unsupported on this platform: {0}")]
    Unsupported(&'static str),
    /// Underlying I/O error.
    #[error("I/O error: {0}")]
    Io(String),
    /// User cancelled an interactive dialog.
    #[error("cancelled by user")]
    Cancelled,
}

/// Offline persistence backend (desktop journal vs Web OPFS / FS Access API).
pub trait StorageBackend {
    /// Persist raw `.vekta` bytes under a logical slot name.
    fn write_bytes(&self, key: &str, data: &[u8]) -> Result<(), PlatformError>;
    /// Load raw `.vekta` bytes from a logical slot name.
    fn read_bytes(&self, key: &str) -> Result<Vec<u8>, PlatformError>;
}

/// Secure BYOK secret storage (Windows Credential Manager vs Web session/opt-in encrypted).
pub trait SecretStore {
    /// Save a secret for a provider ID.
    fn set_secret(&self, provider: &str, secret: &str) -> Result<(), PlatformError>;
    /// Retrieve a stored secret if present.
    fn get_secret(&self, provider: &str) -> Result<Option<String>, PlatformError>;
    /// Remove a stored secret.
    fn delete_secret(&self, provider: &str) -> Result<(), PlatformError>;
}
