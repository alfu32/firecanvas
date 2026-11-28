//! Secret resolution: passwords never live in `.fcx` files — connection
//! definitions carry a `secret_ref` indirection that is resolved **at query
//! time** (DESIGN.md §1, §7).

use crate::error::{DbError, DbResult};

/// Resolves a connection's `secret_ref` to a password.
///
/// The trait is deliberately synchronous and allocation-light: resolution
/// happens once per query/exec call, just before the driver builds its
/// connection string.
///
/// Shipped implementations:
/// - [`EnvSecretResolver`] — `env:<VAR_NAME>`
/// - [`FileSecretResolver`] — `file:<absolute path>`
///
/// TODO(M8.3/M9): an OS-keyring resolver (via the `keyring` crate) so the
/// connection manager UI can store secrets in the user's keyring, per
/// DESIGN.md §4 ("keyring-backed secrets"). Env/File resolvers remain the
/// headless/CI fallbacks.
pub trait SecretResolver: Send + Sync {
    /// Resolve `secret_ref` to a password.
    ///
    /// `Ok(None)` means "no password configured" — drivers then connect
    /// without a password (valid for trust-auth sqlite/local servers).
    /// An unparseable `secret_ref` or a resolution failure is a
    /// [`DbError::Secret`].
    fn resolve(&self, secret_ref: &str) -> DbResult<Option<String>>;
}

/// Resolves refs of the form `env:<VAR_NAME>` against the process
/// environment. The go-to resolver for headless/CI setups.
#[derive(Debug, Clone, Copy, Default)]
pub struct EnvSecretResolver;

impl SecretResolver for EnvSecretResolver {
    fn resolve(&self, secret_ref: &str) -> DbResult<Option<String>> {
        let name = parse_ref(secret_ref, "env")?;
        match std::env::var(name) {
            Ok(v) => Ok(Some(v)),
            Err(std::env::VarError::NotPresent) => Ok(None),
            Err(e @ std::env::VarError::NotUnicode(_)) => Err(DbError::Secret {
                secret_ref: secret_ref.to_owned(),
                message: e.to_string(),
            }),
        }
    }
}

/// Resolves refs of the form `file:<path>` by reading the referenced file.
///
/// Trailing newline(s) are trimmed, so `echo -n`-style secret files created
/// by editors that insist on a final newline work as-is.
#[derive(Debug, Clone, Copy, Default)]
pub struct FileSecretResolver;

impl SecretResolver for FileSecretResolver {
    fn resolve(&self, secret_ref: &str) -> DbResult<Option<String>> {
        let path = parse_ref(secret_ref, "file")?;
        match std::fs::read_to_string(path) {
            Ok(mut s) => {
                while s.ends_with('\n') || s.ends_with('\r') {
                    s.pop();
                }
                Ok(Some(s))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(DbError::Secret {
                secret_ref: secret_ref.to_owned(),
                message: e.to_string(),
            }),
        }
    }
}

/// Tries several resolvers in order; the first one that yields a password
/// wins. If any member answered `Ok(None)`, the chain returns `None` (the
/// ref was understood but has no secret); only when *every* member errors
/// does the last error propagate. Useful to layer keyring → env → file once
/// the keyring resolver lands (see module TODO).
#[derive(Default)]
pub struct ChainResolver {
    resolvers: Vec<Box<dyn SecretResolver>>,
}

impl ChainResolver {
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a resolver to the chain.
    pub fn push(mut self, resolver: impl SecretResolver + 'static) -> Self {
        self.resolvers.push(Box::new(resolver));
        self
    }
}

impl SecretResolver for ChainResolver {
    fn resolve(&self, secret_ref: &str) -> DbResult<Option<String>> {
        let mut last_err: Option<DbError> = None;
        for r in &self.resolvers {
            match r.resolve(secret_ref) {
                Ok(Some(pw)) => return Ok(Some(pw)),
                Ok(None) => return Ok(None),
                Err(e) => last_err = Some(e),
            }
        }
        match last_err {
            Some(e) => Err(e),
            None => Ok(None),
        }
    }
}

/// Parses `<scheme>:<value>` and rejects anything else with a clear error.
fn parse_ref<'a>(secret_ref: &'a str, scheme: &str) -> DbResult<&'a str> {
    secret_ref
        .strip_prefix(&format!("{scheme}:"))
        .filter(|rest| !rest.is_empty())
        .ok_or_else(|| DbError::Secret {
            secret_ref: secret_ref.to_owned(),
            message: format!(
                "expected `{scheme}:<value>` (e.g. {scheme}:MY_SECRET), got `{secret_ref}`"
            ),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_resolver_reads_and_returns_none_when_missing() {
        let r = EnvSecretResolver;
        // Missing var → Ok(None) (drivers connect without password).
        assert_eq!(r.resolve("env:FC_DB_TEST_DEFINITELY_NOT_SET_XYZ").unwrap(), None);

        std::env::set_var("FC_DB_TEST_SECRET", "hunter2");
        assert_eq!(r.resolve("env:FC_DB_TEST_SECRET").unwrap().as_deref(), Some("hunter2"));
    }

    #[test]
    fn env_resolver_rejects_wrong_scheme() {
        let err = EnvSecretResolver.resolve("file:/etc/passwd").unwrap_err();
        assert!(err.to_string().contains("expected `env:<value>`"));
    }

    #[test]
    fn file_resolver_trims_trailing_newlines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret");
        std::fs::write(&path, b"pw123\n").unwrap();

        let r = FileSecretResolver;
        let rf = r.resolve(&format!("file:{}", path.display())).unwrap();
        assert_eq!(rf.as_deref(), Some("pw123"));
    }

    #[test]
    fn file_resolver_missing_file_is_none_not_error() {
        let r = FileSecretResolver;
        assert_eq!(r.resolve("file:/nonexistent/secret/path").unwrap(), None);
    }

    #[test]
    fn chain_first_hit_wins() {
        let chain = ChainResolver::new().push(EnvSecretResolver).push(FileSecretResolver);
        std::env::set_var("FC_DB_TEST_SECRET2", "from-env");
        assert_eq!(chain.resolve("env:FC_DB_TEST_SECRET2").unwrap().as_deref(), Some("from-env"));
        // All members miss (env resolver: unset var is Ok(None)) → None.
        assert_eq!(chain.resolve("env:FC_DB_TEST_DEFINITELY_NOT_SET_XYZ").unwrap(), None);
    }

    #[test]
    fn chain_propagates_last_error_when_no_member_matches() {
        // Only the file resolver owns `file:` refs; an env-style ref errors
        // there and — nothing having matched — the chain surfaces it.
        let chain = ChainResolver::new().push(FileSecretResolver);
        assert!(chain.resolve("env:NO_SUCH_SCHEME").is_err());
    }
}

/// The resolver the app uses: an empty ref means "no password", otherwise
/// `env:<VAR>` or `file:<path>`.
#[derive(Debug, Clone, Copy, Default)]
pub struct DbSecrets;

impl SecretResolver for DbSecrets {
    fn resolve(&self, secret_ref: &str) -> DbResult<Option<String>> {
        if secret_ref.is_empty() {
            Ok(None)
        } else if secret_ref.starts_with("env:") {
            EnvSecretResolver.resolve(secret_ref)
        } else {
            FileSecretResolver.resolve(secret_ref)
        }
    }
}
