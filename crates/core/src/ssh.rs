use crate::error::{Error, Result};
use crate::exec::ExecOutput;
use crate::model::{ConfigBackup, Host, LogEntry};
use crate::store::Store;
use base64::Engine;
use russh::client::{self, Handle};
use russh::keys::{HashAlg, PublicKey, PublicKeyOrCertificate};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::Command as ProcessCommand;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_OUTPUT: usize = 8 * 1024 * 1024;
static KNOWN_HOSTS_LOCK: Mutex<()> = Mutex::new(());
static AUDIT_STORE: OnceLock<Mutex<Option<Store>>> = OnceLock::new();
static KNOWN_HOSTS_OVERRIDE: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
static TRANSPORT_OVERRIDE: OnceLock<Mutex<Option<String>>> = OnceLock::new();

/// Force `russh`, `openssh`, or `auto` for this process. Primarily useful for
/// tests; the CLI/GUI use `GOPANEL_SSH_TRANSPORT` instead.
pub fn set_transport_preference(mode: &str) {
    let slot = TRANSPORT_OVERRIDE.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = slot.lock() {
        *guard = Some(mode.to_ascii_lowercase());
    }
}

fn transport_preference() -> String {
    if let Some(slot) = TRANSPORT_OVERRIDE.get()
        && let Ok(guard) = slot.lock()
        && let Some(mode) = guard.as_ref()
    {
        return mode.clone();
    }
    std::env::var("GOPANEL_SSH_TRANSPORT")
        .unwrap_or_else(|_| "auto".to_string())
        .to_ascii_lowercase()
}

/// Point the audit/config-backup sink at the SQLite database. Called once by
/// the CLI/GUI after opening the store. If it cannot be opened, auditing is a
/// no-op rather than breaking remote operations.
pub fn set_store_path(path: impl Into<std::path::PathBuf>) {
    let path = path.into();
    let known_hosts = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(|parent| parent.join("known_hosts"))
        .unwrap_or_else(Store::known_hosts_path);
    let hosts_slot = KNOWN_HOSTS_OVERRIDE.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = hosts_slot.lock() {
        *guard = Some(known_hosts);
    }
    let store = Store::open(&path).ok();
    let slot = AUDIT_STORE.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = slot.lock() {
        *guard = store;
    }
}

fn known_hosts_path() -> PathBuf {
    if let Some(slot) = KNOWN_HOSTS_OVERRIDE.get()
        && let Ok(guard) = slot.lock()
        && let Some(path) = guard.as_ref()
    {
        return path.clone();
    }
    Store::known_hosts_path()
}

fn with_store(f: impl FnOnce(&Store)) {
    let Some(slot) = AUDIT_STORE.get() else {
        return;
    };
    let Ok(guard) = slot.lock() else { return };
    if let Some(store) = guard.as_ref() {
        f(store);
    }
}

fn redact_command(command: &str) -> String {
    if command.contains("base64 -w 0") {
        return "read_file (content redacted)".to_string();
    }
    if command.contains("base64 -d") {
        return "write_file (content redacted)".to_string();
    }
    if command.contains("pure-pw") && command.contains("printf") {
        return "pure-pw (credentials redacted)".to_string();
    }
    if command.contains("doveadm pw") {
        return "doveadm pw (password redacted)".to_string();
    }
    if command.contains("/etc/dovecot/users") && command.contains("printf") {
        return "write dovecot users (hash redacted)".to_string();
    }
    let mut out = command.to_string();
    for key in ["IDENTIFIED BY '", "PASSWORD '", "pwd:'"] {
        out = redact_between(&out, key, "'");
    }
    out = redact_between(&out, "--user '", "'");
    for key in [
        "AWS_ACCESS_KEY_ID=",
        "AWS_SECRET_ACCESS_KEY=",
        "--access_key=",
        "--secret_key=",
    ] {
        out = redact_until_space(&out, key);
    }
    let mut chars = out.chars();
    let truncated: String = chars.by_ref().take(4096).collect();
    if chars.next().is_some() {
        format!("{truncated}…")
    } else {
        truncated
    }
}

/// Replace every value between `start` and the next unescaped `end` with `***`.
/// All occurrences are redacted: a command can contain the same secret more
/// than once (e.g. PostgreSQL `ALTER ROLE … PASSWORD` and `CREATE ROLE …`).
/// When `end` is `"'"`, SQL-doubled (`''`) and backslash-escaped (`\'`) quotes
/// are skipped so passwords containing quotes cannot leak their tail.
fn redact_between(input: &str, start: &str, end: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find(start) {
        let from = pos + start.len();
        out.push_str(&rest[..from]);
        let tail = &rest[from..];
        let found_end = if end == "'" {
            find_unescaped_single_quote(tail)
        } else {
            tail.find(end)
        };
        match found_end {
            Some(rel_end) => {
                out.push_str("***");
                rest = &tail[rel_end..];
            }
            None => {
                out.push_str("***");
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

fn find_unescaped_single_quote(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if bytes[i] == b'\'' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                i += 2;
                continue;
            }
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Replace every value following `start` up to the next whitespace.
fn redact_until_space(input: &str, start: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find(start) {
        let from = pos + start.len();
        out.push_str(&rest[..from]);
        out.push_str("***");
        rest = &rest[from..];
        let to = rest.find(char::is_whitespace).unwrap_or(rest.len());
        rest = &rest[to..];
    }
    out.push_str(rest);
    out
}

/// TOFU host-key verification.
///
/// The first time a host is seen its SHA-256 fingerprint is pinned in
/// `known_hosts` next to the database (mode `0600`). Later connections must
/// present the same key. Set `GOPANEL_STRICT_HOST_KEYS=1` to reject unknown
/// hosts instead of pinning them on first use.
pub struct ClientHandler {
    target: String,
    seen: Arc<Mutex<Option<String>>>,
    error: Arc<Mutex<Option<String>>>,
    accept_new: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum HostKeyDecision {
    Match,
    Added,
    Unknown,
    Mismatch(String),
}

impl client::Handler for ClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> std::result::Result<bool, Self::Error> {
        let fingerprint = fingerprint_of(server_public_key);
        match check_known_host(&self.target, &fingerprint, self.accept_new) {
            Ok(HostKeyDecision::Match) | Ok(HostKeyDecision::Added) => {
                if let Ok(mut seen) = self.seen.lock() {
                    *seen = Some(fingerprint);
                }
                Ok(true)
            }
            Ok(HostKeyDecision::Unknown) => {
                set_error(
                    &self.error,
                    format!(
                        "unknown SSH host key for {} ({}); add it to the known_hosts file next to the GOPanel database, \
                         or unset GOPANEL_STRICT_HOST_KEYS to pin it on first use",
                        self.target, fingerprint
                    ),
                );
                Ok(false)
            }
            Ok(HostKeyDecision::Mismatch(stored)) => {
                set_error(
                    &self.error,
                    format!(
                        "SSH host key mismatch for {}: stored {stored}, server presented {fingerprint}. \
                         Refusing to connect (possible man-in-the-middle attack).",
                        self.target
                    ),
                );
                Ok(false)
            }
            Err(err) => {
                set_error(&self.error, format!("host key verification failed: {err}"));
                Ok(false)
            }
        }
    }
}

fn is_kex_mismatch(err: &Error) -> bool {
    matches!(err, Error::Ssh(message)
        if message.contains("No common Kex algorithm")
            || message.contains("sntrup761x25519-sha512"))
}

/// Turn a generic connection error into an actionable message, especially for
/// servers that only offer a KEX algorithm this client does not implement.
fn map_connect_error(err: russh::Error) -> Error {
    if let russh::Error::NoCommonAlgo {
        kind: russh::AlgorithmKind::Kex,
        theirs,
        ..
    } = &err
    {
        let pq_only = theirs
            .iter()
            .any(|algorithm| algorithm.starts_with("sntrup761x25519-sha512"));
        let hint = if pq_only {
            "The server only offers sntrup761x25519-sha512@openssh.com, which this client does not implement.              Enable a common algorithm on the server, for example:\n\n               # /etc/ssh/sshd_config or /etc/ssh/sshd_config.d/*.conf\n               KexAlgorithms +curve25519-sha256,curve25519-sha256@libssh.org,diffie-hellman-group-exchange-sha256\n\n               sudo sshd -t && sudo systemctl reload ssh   # use 'sshd' on RHEL/Fedora\n\n             Then verify with: ssh -o KexAlgorithms=curve25519-sha256 <user>@<host>.              The system OpenSSH client also supports sntrup761x25519-sha512@openssh.com if the server cannot be changed."
        } else {
            "No common key-exchange algorithm. Enable curve25519-sha256 or diffie-hellman-group14-sha256 on the server."
        };
        return Error::Ssh(format!("{err}\n\n{hint}"));
    }
    Error::Ssh(err.to_string())
}

fn set_error(slot: &Arc<Mutex<Option<String>>>, message: String) {
    if let Ok(mut err) = slot.lock() {
        *err = Some(message);
    }
}

fn fingerprint_of(key: &PublicKeyOrCertificate) -> String {
    let public_key: PublicKey = match key {
        PublicKeyOrCertificate::PublicKey { key, .. } => key.clone(),
        PublicKeyOrCertificate::Certificate(cert) => PublicKey::new(cert.public_key().clone(), ""),
    };
    public_key.fingerprint(HashAlg::Sha256).to_string()
}

fn accept_new_host_keys() -> bool {
    !matches!(
        std::env::var("GOPANEL_STRICT_HOST_KEYS").as_deref(),
        Ok("1") | Ok("true") | Ok("yes")
    )
}

fn check_known_host(target: &str, fingerprint: &str, accept_new: bool) -> Result<HostKeyDecision> {
    check_known_host_at(&known_hosts_path(), target, fingerprint, accept_new)
}

fn check_known_host_at(
    path: &Path,
    target: &str,
    fingerprint: &str,
    accept_new: bool,
) -> Result<HostKeyDecision> {
    let _guard = KNOWN_HOSTS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let content = std::fs::read_to_string(path).unwrap_or_default();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut it = line.split_whitespace();
        let Some(host) = it.next() else { continue };
        let Some(stored) = it.next() else { continue };
        let matches = host == target || host.split(',').any(|h| h == target);
        if matches {
            return if stored == fingerprint {
                Ok(HostKeyDecision::Match)
            } else {
                Ok(HostKeyDecision::Mismatch(stored.to_string()))
            };
        }
    }
    if !accept_new {
        return Ok(HostKeyDecision::Unknown);
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        // The database directory was already secured by Store::open; don't
        // chmod a shared system temp directory when a custom path is used.
        std::fs::create_dir_all(parent)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    writeln!(file, "{target} {fingerprint}")?;
    crate::store::secure_file(path)?;
    Ok(HostKeyDecision::Added)
}

enum Transport {
    Russh(Handle<ClientHandler>),
    OpenSsh(Box<OpenSshSession>),
}

/// (identity of the host it was opened for, the session)
type PollSlot = Option<(String, SshSession)>;

/// One long-lived, authenticated session for periodic read-only polling
/// (dashboard gauges, the live firewall console).
///
/// Without it every refresh opens a new SSH connection, authenticates, probes
/// sudo, and disconnects — a login every few seconds that floods the server's
/// auth log. Audit logging is disabled on the pooled session so polling does
/// not fill the local database either.
#[derive(Clone, Default)]
pub struct PollSession {
    slot: Arc<tokio::sync::Mutex<PollSlot>>,
}

/// Exclusive access to the pooled session; see [`PollSession::acquire`].
pub struct PollGuard {
    guard: tokio::sync::OwnedMutexGuard<PollSlot>,
}

impl PollSession {
    pub fn new() -> Self {
        Self::default()
    }

    fn identity(host: &Host) -> String {
        let mut hasher = Sha256::new();
        for part in [
            host.password.as_str(),
            host.sudo_password.as_str(),
            host.private_key.as_str(),
            host.key_password.as_str(),
        ] {
            hasher.update(part.as_bytes());
            hasher.update(b"\0");
        }
        let cred_hash = format!("{:x}", hasher.finalize());
        format!(
            "{}|{}|{}|{}|{}|{}",
            host.key, host.hostname, host.port, host.username, host.authentication, cred_hash
        )
    }

    /// Lock the poller, reusing the cached session when it belongs to `host`
    /// and connecting a new one otherwise.
    pub async fn acquire(&self, host: &Host) -> Result<PollGuard> {
        let mut guard = self.slot.clone().lock_owned().await;
        let identity = Self::identity(host);
        let reuse = matches!(guard.as_ref(), Some((id, _)) if *id == identity);
        if !reuse {
            if let Some((_, old)) = guard.take() {
                old.disconnect().await;
            }
            let mut session = SshSession::connect(host).await?;
            session.set_audit(false);
            *guard = Some((identity, session));
        }
        Ok(PollGuard { guard })
    }

    /// Close the cached session (e.g. on log-out or when polling stops).
    pub async fn close(&self) {
        let mut guard = self.slot.lock().await;
        if let Some((_, session)) = guard.take() {
            session.disconnect().await;
        }
    }
}

impl PollGuard {
    /// The pooled session. Always present while the guard is held.
    pub fn session(&mut self) -> Result<&mut SshSession> {
        self.guard
            .as_mut()
            .map(|(_, session)| session)
            .ok_or_else(|| Error::Other("polling session is not connected".into()))
    }

    /// Drop the cached session after an error so the next poll reconnects.
    pub async fn invalidate(mut self) {
        if let Some((_, session)) = self.guard.take() {
            session.disconnect().await;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SudoMode {
    /// Already connected as root (`uid == 0`); no `sudo` binary required.
    DirectRoot,
    /// `sudo -n true` succeeded (NOPASSWD).
    NoPasswd,
    /// `sudo -S` requires a password on stdin.
    Password,
}

/// An authenticated SSH session. Commands are executed on a fresh channel;
/// privileged commands are wrapped by [`crate::exec::CommandBuilder`].
pub struct SshSession {
    transport: Transport,
    host: Host,
    /// SHA-256 fingerprint observed during this connection. Empty when the
    /// system OpenSSH fallback is in use (it uses OpenSSH's known_hosts file).
    pub host_key_fingerprint: String,
    sudo_mode: Option<SudoMode>,
    /// When false, commands are not written to the local audit log. Used by
    /// read-only polling (the live firewall console) so it does not flood
    /// the database.
    audit: bool,
}

impl SshSession {
    /// Connect and authenticate using the host's configured auth method.
    ///
    /// `GOPANEL_SSH_TRANSPORT` can be `russh`, `openssh`, or `auto` (default).
    /// In `auto` mode, a KEX mismatch falls back to the system OpenSSH client,
    /// which supports algorithms such as `sntrup761x25519-sha512@openssh.com`
    /// that `russh` does not implement.
    pub async fn connect(host: &Host) -> Result<Self> {
        let mode = transport_preference();
        if mode == "openssh" {
            return Self::connect_openssh(host).await;
        }
        match Self::connect_russh(host).await {
            Ok(session) => Ok(session),
            Err(err) if mode == "auto" && is_kex_mismatch(&err) => {
                match Self::connect_openssh(host).await {
                    Ok(session) => Ok(session),
                    Err(fallback) => Err(Error::Ssh(format!(
                        "{err}\n\nOpenSSH fallback also failed: {fallback}\n\
                         Set GOPANEL_SSH_TRANSPORT=openssh to force the fallback, or fix the server KEX."
                    ))),
                }
            }
            Err(err) => Err(err),
        }
    }

    async fn connect_openssh(host: &Host) -> Result<Self> {
        let session = OpenSshSession::new(host)?;
        let probe = session.exec("true", None, COMMAND_TIMEOUT).await?;
        if !probe.ok() {
            return Err(Error::Auth(host.username.clone(), host.hostname.clone()));
        }
        Ok(SshSession {
            transport: Transport::OpenSsh(Box::new(session)),
            host: host.clone(),
            host_key_fingerprint: String::new(),
            sudo_mode: None,
            audit: true,
        })
    }

    async fn connect_russh(host: &Host) -> Result<Self> {
        let config = Arc::new(client::Config {
            inactivity_timeout: Some(Duration::from_secs(120)),
            keepalive_interval: Some(Duration::from_secs(30)),
            nodelay: true,
            ..Default::default()
        });
        let target = format!(
            "{}:{}",
            host.hostname.trim().to_ascii_lowercase(),
            host.port
        );
        let seen = Arc::new(Mutex::new(None));
        let error = Arc::new(Mutex::new(None));
        let handler = ClientHandler {
            target: target.clone(),
            seen: seen.clone(),
            error: error.clone(),
            accept_new: accept_new_host_keys(),
        };
        let addr = (host.hostname.as_str(), host.port);
        let mut handle =
            match tokio::time::timeout(CONNECT_TIMEOUT, client::connect(config, addr, handler))
                .await
            {
                Ok(Ok(handle)) => handle,
                Ok(Err(err)) => {
                    if let Some(detail) = error.lock().ok().and_then(|mut slot| slot.take()) {
                        return Err(Error::Ssh(detail));
                    }
                    return Err(map_connect_error(err));
                }
                Err(_) => {
                    return Err(Error::Ssh(format!(
                        "connection to {target} timed out after {}s",
                        CONNECT_TIMEOUT.as_secs()
                    )));
                }
            };

        let ok = tokio::time::timeout(CONNECT_TIMEOUT, async {
            match host.authentication.as_str() {
                "agent" => Self::auth_agent(&mut handle, host).await,
                "key" => {
                    let key_ok = if host.private_key.trim().is_empty() {
                        false
                    } else {
                        Self::auth_key(&mut handle, host).await?
                    };
                    if key_ok {
                        Ok(true)
                    } else if std::env::var_os("SSH_AUTH_SOCK").is_some() {
                        Self::auth_agent(&mut handle, host).await
                    } else {
                        Ok(false)
                    }
                }
                _ => {
                    let mut ok = Self::auth_password(&mut handle, host).await?;
                    if !ok && !host.password.is_empty() {
                        ok = Self::auth_keyboard(&mut handle, host)
                            .await
                            .unwrap_or(false);
                    }
                    if !ok && std::env::var_os("SSH_AUTH_SOCK").is_some() {
                        ok = Self::auth_agent(&mut handle, host).await.unwrap_or(false);
                    }
                    Ok(ok)
                }
            }
        })
        .await
        .map_err(|_| Error::Ssh(format!("authentication to {target} timed out")))??;

        if !ok {
            return Err(Error::Auth(host.username.clone(), host.hostname.clone()));
        }

        let fingerprint = seen
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
            .unwrap_or_default();
        Ok(SshSession {
            transport: Transport::Russh(handle),
            host: host.clone(),
            host_key_fingerprint: fingerprint,
            sudo_mode: None,
            audit: true,
        })
    }

    async fn auth_password(handle: &mut Handle<ClientHandler>, host: &Host) -> Result<bool> {
        handle
            .authenticate_password(&host.username, &host.password)
            .await
            .map(|result| result.success())
            .map_err(|e| Error::Ssh(e.to_string()))
    }

    /// Keyboard-interactive fallback. Answers password prompts with the stored
    /// password and OTP/token prompts with `GOPANEL_OTP`, which covers simple
    /// password+2FA setups without a per-host OTP prompt.
    async fn auth_keyboard(handle: &mut Handle<ClientHandler>, host: &Host) -> Result<bool> {
        let mut response = handle
            .authenticate_keyboard_interactive_start(&host.username, None)
            .await
            .map_err(|e| Error::Ssh(format!("keyboard-interactive: {e}")))?;
        let otp = std::env::var("GOPANEL_OTP").ok();
        loop {
            match response {
                russh::client::KeyboardInteractiveAuthResponse::Success => return Ok(true),
                russh::client::KeyboardInteractiveAuthResponse::Failure { .. } => {
                    return Ok(false);
                }
                russh::client::KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                    if prompts.is_empty() {
                        return Ok(false);
                    }
                    let answers = prompts
                        .iter()
                        .map(|prompt| {
                            let text = prompt.prompt.to_ascii_lowercase();
                            if text.contains("password") {
                                host.password.clone()
                            } else if text.contains("code")
                                || text.contains("otp")
                                || text.contains("token")
                            {
                                otp.clone().unwrap_or_default()
                            } else {
                                String::new()
                            }
                        })
                        .collect();
                    response = handle
                        .authenticate_keyboard_interactive_respond(answers)
                        .await
                        .map_err(|e| Error::Ssh(format!("keyboard-interactive: {e}")))?;
                }
            }
        }
    }

    #[cfg(unix)]
    async fn auth_agent(handle: &mut Handle<ClientHandler>, host: &Host) -> Result<bool> {
        use russh::keys::agent::client::AgentClient;
        let mut agent = AgentClient::connect_env()
            .await
            .map_err(|e| Error::Ssh(format!("SSH agent: {e}")))?;
        let identities = agent
            .request_identities()
            .await
            .map_err(|e| Error::Ssh(format!("SSH agent identities: {e}")))?;
        for identity in identities {
            let key = identity.public_key().into_owned();
            let hash = if key.algorithm().is_rsa() {
                handle
                    .best_supported_rsa_hash()
                    .await
                    .map_err(|e| Error::Ssh(format!("RSA hash negotiation: {e}")))?
                    .flatten()
            } else {
                None
            };
            let result = handle
                .authenticate_publickey_with(&host.username, key, hash, &mut agent)
                .await
                .map_err(|e| Error::Ssh(format!("SSH agent authentication: {e}")))?;
            if result.success() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    #[cfg(not(unix))]
    async fn auth_agent(_handle: &mut Handle<ClientHandler>, _host: &Host) -> Result<bool> {
        Ok(false)
    }

    async fn auth_key(handle: &mut Handle<ClientHandler>, host: &Host) -> Result<bool> {
        let pass = if host.key_password.is_empty() {
            None
        } else {
            Some(host.key_password.as_str())
        };
        let key = russh::keys::decode_secret_key(&host.private_key, pass)
            .map_err(|e| Error::Ssh(format!("private key: {e}")))?;
        // RSA keys default to legacy ssh-rsa (SHA-1) when the hash is `None`,
        // which modern OpenSSH servers reject. Negotiate the best hash.
        let hash = handle
            .best_supported_rsa_hash()
            .await
            .map_err(|e| Error::Ssh(format!("RSA hash negotiation: {e}")))?
            .flatten();
        let key = russh::keys::PrivateKeyWithHashAlg::new(Arc::new(key), hash);
        let ok = handle
            .authenticate_publickey(&host.username, key)
            .await
            .map_err(|e| Error::Ssh(e.to_string()))?
            .success();
        Ok(ok)
    }

    /// Enable or disable audit logging for this session (on by default).
    pub fn set_audit(&mut self, enabled: bool) {
        self.audit = enabled;
    }

    /// The host this session is connected to.
    pub fn host(&self) -> &Host {
        &self.host
    }

    /// Run a raw command, returning stdout/stderr/exit code.
    pub async fn exec(&mut self, command: &str) -> Result<ExecOutput> {
        self.exec_timeout(command, COMMAND_TIMEOUT).await
    }

    /// Run a raw command with an explicit timeout (used by long installers).
    pub async fn exec_timeout(&mut self, command: &str, timeout: Duration) -> Result<ExecOutput> {
        self.exec_with_stdin_timeout(command, None, timeout).await
    }

    /// Run a command, optionally feeding stdin (used to answer `sudo -S`).
    ///
    /// stdin is always closed after any input so commands that read stdin do
    /// not block forever. The whole exchange is bounded by
    /// [`COMMAND_TIMEOUT`] and output is capped at [`MAX_OUTPUT`].
    pub async fn exec_with_stdin(
        &mut self,
        command: &str,
        stdin: Option<&[u8]>,
    ) -> Result<ExecOutput> {
        self.exec_with_stdin_timeout(command, stdin, COMMAND_TIMEOUT)
            .await
    }

    /// Run a command with an explicit timeout and optional stdin.
    pub async fn exec_with_stdin_timeout(
        &mut self,
        command: &str,
        stdin: Option<&[u8]>,
        timeout: Duration,
    ) -> Result<ExecOutput> {
        let output = match &mut self.transport {
            Transport::Russh(handle) => Self::exec_russh(handle, command, stdin, timeout).await?,
            Transport::OpenSsh(session) => session.exec(command, stdin, timeout).await?,
        };
        self.record_audit(command, &output);
        Ok(output)
    }

    async fn exec_russh(
        handle: &mut Handle<ClientHandler>,
        command: &str,
        stdin: Option<&[u8]>,
        timeout: Duration,
    ) -> Result<ExecOutput> {
        let mut channel = handle
            .channel_open_session()
            .await
            .map_err(|e| Error::Ssh(e.to_string()))?;

        channel
            .exec(true, command)
            .await
            .map_err(|e| Error::Ssh(e.to_string()))?;

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut exit_code: Option<u32> = None;
        let mut signalled = false;
        let mut too_large = false;

        // The timeout covers sending stdin as well as reading output, so a
        // stalled upload cannot hang the caller forever.
        let exchange = async {
            if let Some(input) = stdin {
                channel
                    .data(input)
                    .await
                    .map_err(|e| Error::Ssh(e.to_string()))?;
            }
            channel.eof().await.map_err(|e| Error::Ssh(e.to_string()))?;
            while let Some(msg) = channel.wait().await {
                match msg {
                    russh::ChannelMsg::Data { data } => {
                        if stdout.len() + data.len() > MAX_OUTPUT {
                            too_large = true;
                            break;
                        }
                        stdout.extend_from_slice(&data);
                    }
                    russh::ChannelMsg::ExtendedData { data, .. } => {
                        if stderr.len() + data.len() > MAX_OUTPUT {
                            too_large = true;
                            break;
                        }
                        stderr.extend_from_slice(&data);
                    }
                    russh::ChannelMsg::ExitStatus { exit_status } => exit_code = Some(exit_status),
                    russh::ChannelMsg::ExitSignal { .. } => signalled = true,
                    russh::ChannelMsg::Eof | russh::ChannelMsg::Close => {}
                    _ => {}
                }
            }
            Ok::<(), Error>(())
        };

        tokio::time::timeout(timeout, exchange)
            .await
            .map_err(|_| {
                Error::Ssh(format!(
                    "remote command timed out after {}s",
                    timeout.as_secs()
                ))
            })??;

        if too_large {
            return Err(Error::Other(format!(
                "remote output exceeded {} bytes",
                MAX_OUTPUT
            )));
        }

        // A command killed by a signal (OOM killer, timeout, …) sends
        // `exit-signal` instead of `exit-status`. Never report that as success.
        let exit_code = match exit_code {
            Some(code) => code,
            None => {
                stderr.extend_from_slice(if signalled {
                    b"\nremote command was terminated by a signal".as_slice()
                } else {
                    b"\nremote command ended without an exit status".as_slice()
                });
                255
            }
        };

        Ok(ExecOutput {
            stdout: String::from_utf8_lossy(&stdout).to_string(),
            stderr: String::from_utf8_lossy(&stderr).to_string(),
            exit_code,
        })
    }

    fn record_audit(&self, command: &str, output: &ExecOutput) {
        if !self.audit {
            return;
        }
        // Probe commands are noisy and not user actions.
        if command.starts_with("sudo -n ") || command.starts_with("if [ \"$(id -u)\"") {
            return;
        }
        let response: String = if command.contains("doveadm pw")
            || command.contains("pure-pw")
            || command.contains("base64 -w 0")
            || command.contains("base64 -d")
        {
            String::new()
        } else {
            format!("{}{}", output.stdout, output.stderr)
                .chars()
                .take(16 * 1024)
                .collect()
        };
        let entry = LogEntry {
            date: chrono::Utc::now().timestamp(),
            server_key: self.host.key.clone(),
            command: redact_command(command),
            response: redact_command(&response),
            cache: false,
        };
        with_store(|store| {
            let _ = store.insert_log(&entry);
        });
    }

    /// Persist a snapshot of a remote config file before overwriting it.
    pub fn record_config_backup(&self, service: &str, file: &str, content: &str) {
        let entry = ConfigBackup {
            content: content.chars().take(1_000_000).collect(),
            timestamp: chrono::Utc::now().to_rfc3339(),
            file: file.to_string(),
            service: service.to_string(),
            server_key: self.host.key.clone(),
        };
        with_store(|store| {
            let _ = store.insert_config_backup(&entry);
        });
    }

    /// Write a remote file without putting its contents in the command line.
    ///
    /// The payload is streamed (base64) into a mode-0600 temp file owned by the
    /// SSH user, then `sudo` moves it into place and sets the final mode. This
    /// avoids both the `exec` command-length limit and leaking file contents
    /// into the remote process list.
    pub async fn write_file(&mut self, path: &str, content: &[u8], mode: u32) -> Result<()> {
        self.write_file_as(path, content, mode, false).await
    }

    /// Write a root-owned configuration file. The upload staging file is owned
    /// by the SSH user, so privileged files must be chowned before the move.
    pub async fn write_file_root(&mut self, path: &str, content: &[u8], mode: u32) -> Result<()> {
        self.write_file_as(path, content, mode, true).await
    }

    /// Stream `content` into a fresh mode-0600 temp file owned by the SSH
    /// user and return its path. Nothing secret appears on a command line:
    /// the payload travels on the channel's stdin.
    async fn upload_temp(&mut self, content: &[u8]) -> Result<String> {
        let b64 = base64::engine::general_purpose::STANDARD.encode(content);
        let tmp = format!("/tmp/gopanel-upload-{}", crate::exec::random_suffix());
        let upload = format!("umask 077; base64 -d > {}", crate::exec::sh_quote(&tmp));
        let out = self.exec_with_stdin(&upload, Some(b64.as_bytes())).await?;
        if !out.ok() {
            let _ = self
                .exec(&format!("rm -f {}", crate::exec::sh_quote(&tmp)))
                .await;
            return Err(Error::Command {
                exit_code: out.exit_code,
                stderr: format!("upload temp file: {}", out.detail()),
            });
        }
        Ok(tmp)
    }

    /// Run a privileged command with `input` on its stdin.
    ///
    /// Use this for anything secret (SQL with passwords, passwords for
    /// `pure-pw`/`openssl passwd`, cloud credentials). `sudo` logs the full
    /// command line to the server's auth log and other users can read it via
    /// `ps`, so secrets must never be interpolated into the command itself.
    /// The input is staged in a mode-0600 temp file and redirected into the
    /// command by the root shell, then removed.
    pub async fn sudo_with_input(&mut self, inner: &str, input: &[u8]) -> Result<ExecOutput> {
        self.sudo_with_input_as(None, inner, input).await
    }

    /// Like [`Self::sudo_with_input`], running `inner` as `user` (for example
    /// `postgres`). The root shell opens the staged file, so `user` does not
    /// need permission to read it.
    pub async fn sudo_with_input_as(
        &mut self,
        user: Option<&str>,
        inner: &str,
        input: &[u8],
    ) -> Result<ExecOutput> {
        if let Some(user) = user
            && !crate::service::is_safe_token(user)
        {
            return Err(Error::Invalid(format!("invalid sudo user: {user}")));
        }
        let tmp = self.upload_temp(input).await?;
        let run = match user {
            Some(user) => format!(
                "if command -v sudo >/dev/null 2>&1; then \
                   sudo -n -u {u} -- /bin/bash -c {c}; \
                 else su -s /bin/bash {u} -c {c}; fi",
                u = crate::exec::sh_quote(user),
                c = crate::exec::sh_quote(inner),
            ),
            None => format!("/bin/bash -c {}", crate::exec::sh_quote(inner)),
        };
        let script = format!(
            "t={tmp}; {run} < \"$t\"; rc=$?; rm -f \"$t\"; exit $rc",
            tmp = crate::exec::sh_quote(&tmp),
        );
        let out = self.sudo(&script).await;
        if out.is_err() {
            let _ = self
                .exec(&format!("rm -f {}", crate::exec::sh_quote(&tmp)))
                .await;
        }
        out
    }

    async fn write_file_as(
        &mut self,
        path: &str,
        content: &[u8],
        mode: u32,
        root_owned: bool,
    ) -> Result<()> {
        let tmp = self.upload_temp(content).await?;
        let chown = if root_owned {
            " && chown root:root \"$t\""
        } else {
            ""
        };
        // `mv` keeps the SELinux label of the /tmp staging file, which
        // httpd/nginx are not allowed to read on enforcing hosts; relabel the
        // destination when restorecon is available.
        let commit = format!(
            "t={tmp}; chmod {mode:o} \"$t\"{chown} && mv -f \"$t\" {path}; \
             rc=$?; \
             if [ $rc -eq 0 ] && command -v restorecon >/dev/null 2>&1; then \
               restorecon {path} >/dev/null 2>&1 || true; \
             fi; \
             rm -f \"$t\"; exit $rc",
            tmp = crate::exec::sh_quote(&tmp),
            mode = mode,
            chown = chown,
            path = crate::exec::sh_quote(path),
        );
        let out = self.sudo(&commit).await?;
        if !out.ok() {
            let _ = self
                .exec(&format!("rm -f {}", crate::exec::sh_quote(&tmp)))
                .await;
        }
        Self::expect_ok(out, "install remote file")?;
        Ok(())
    }

    /// Run a privileged command through `sudo -S`, feeding the password on stdin.
    ///
    /// A one-time `sudo -n true` probe detects NOPASSWD setups; in that case no
    /// password is sent. `sudo_password` is used when configured, otherwise the
    /// SSH password is used as a fallback for password-authenticated hosts.
    pub async fn sudo(&mut self, inner: &str) -> Result<ExecOutput> {
        self.sudo_inner(inner, None, COMMAND_TIMEOUT).await
    }

    /// Run a privileged command with an explicit timeout (long installers).
    pub async fn sudo_timeout(&mut self, inner: &str, timeout: Duration) -> Result<ExecOutput> {
        self.sudo_inner(inner, None, timeout).await
    }

    /// Run a privileged command as another user (`sudo -S -u <user>`).
    pub async fn sudo_as(&mut self, user: &str, inner: &str) -> Result<ExecOutput> {
        if !crate::service::is_safe_token(user) {
            return Err(Error::Invalid(format!("invalid sudo user: {user}")));
        }
        self.sudo_inner(inner, Some(user), COMMAND_TIMEOUT).await
    }

    async fn sudo_inner(
        &mut self,
        inner: &str,
        user: Option<&str>,
        timeout: Duration,
    ) -> Result<ExecOutput> {
        let mode = if let Some(cached) = self.sudo_mode {
            cached
        } else {
            let probe = self
                .exec(
                    "if [ \"$(id -u)\" -eq 0 ]; then echo root; \
                     elif sudo -n true 2>/dev/null; then echo nopasswd; \
                     else echo password; fi",
                )
                .await?;
            let detected = match probe.stdout.trim() {
                "root" => SudoMode::DirectRoot,
                "nopasswd" => SudoMode::NoPasswd,
                _ => SudoMode::Password,
            };
            self.sudo_mode = Some(detected);
            detected
        };

        if mode == SudoMode::DirectRoot {
            let cmd = match user {
                Some(u) => format!(
                    "if command -v sudo >/dev/null 2>&1; then \
                       sudo -n -u {u} -- /bin/bash -c {c}; \
                     else su -s /bin/bash {u} -c {c}; fi",
                    u = crate::exec::sh_quote(u),
                    c = crate::exec::sh_quote(inner),
                ),
                None => format!("/bin/bash -c {}", crate::exec::sh_quote(inner)),
            };
            return self.exec_timeout(&cmd, timeout).await;
        }

        let cmd = match user {
            Some(user) => crate::exec::CommandBuilder::new().as_user(user).wrap(inner),
            None => crate::exec::CommandBuilder::new().wrap(inner),
        };

        if mode == SudoMode::NoPasswd {
            if let Some(u) = user {
                let probe_cmd = format!("sudo -n -u {} true", crate::exec::sh_quote(u));
                if self.exec(&probe_cmd).await?.ok() {
                    return self.exec_timeout(&cmd, timeout).await;
                }
            } else {
                return self.exec_timeout(&cmd, timeout).await;
            }
        }

        let password = if !self.host.sudo_password.is_empty() {
            &self.host.sudo_password
        } else {
            &self.host.password
        };
        if password.is_empty() {
            return Err(Error::Invalid(format!(
                "sudo requires a password for {}@{}; set a sudo password for this host or configure NOPASSWD",
                self.host.username, self.host.hostname
            )));
        }
        let input = format!("{password}\n");
        self.exec_with_stdin_timeout(&cmd, Some(input.as_bytes()), timeout)
            .await
    }

    /// Fail if an output's exit code is non-zero, surfacing stderr (or stdout
    /// when the command redirected stderr into it).
    pub fn expect_ok(out: ExecOutput, ctx: &str) -> Result<ExecOutput> {
        if out.ok() {
            Ok(out)
        } else {
            Err(Error::Command {
                exit_code: out.exit_code,
                stderr: format!("{ctx}: {}", out.detail()),
            })
        }
    }

    pub async fn disconnect(&self) {
        if let Transport::Russh(handle) = &self.transport {
            let _ = handle
                .disconnect(russh::Disconnect::ByApplication, "", "en")
                .await;
        }
    }
}

/// System OpenSSH fallback used when `russh` cannot negotiate the server's KEX.
///
/// The password/key passphrase is written to a mode-0600 file for `SSH_ASKPASS`;
/// host keys use a separate OpenSSH-format known_hosts file. Temp files are
/// removed when the session is dropped.
struct OpenSshSession {
    host: Host,
    ssh_bin: String,
    base: PathBuf,
    askpass: PathBuf,
    control_path: PathBuf,
    password_file: Option<PathBuf>,
    key_file: Option<PathBuf>,
    known_hosts: PathBuf,
    strict: bool,
}

impl OpenSshSession {
    fn new(host: &Host) -> Result<Self> {
        let ssh_bin = std::env::var("GOPANEL_SSH_BIN").unwrap_or_else(|_| "ssh".to_string());
        Self::new_with_bin(host, ssh_bin)
    }

    fn new_with_bin(host: &Host, ssh_bin: String) -> Result<Self> {
        // The destination is passed to the `ssh` binary as an argument. A value
        // starting with `-` would be parsed as an option (e.g. `-oProxyCommand`)
        // and run a local command, so reject it outright.
        crate::model::validate_destination(host)?;
        let base =
            std::env::temp_dir().join(format!("gopanel-openssh-{}", crate::exec::random_suffix()));
        std::fs::create_dir_all(&base)?;
        crate::store::secure_dir(&base)?;

        let askpass = base.join("askpass.sh");
        std::fs::write(
            &askpass,
            r#"#!/bin/sh
case "$1" in
  *[Cc]ode*|*[Oo][Tt][Pp]*|*[Tt]oken*) printf '%s\n' "${GOPANEL_OTP:-}" ;;
  *) [ -n "${GOPANEL_ASKPASS_FILE:-}" ] && cat "$GOPANEL_ASKPASS_FILE" ;;
esac
"#,
        )?;
        set_mode(&askpass, 0o700)?;
        let control_path = base.join("ctrl.sock");

        let secret = match host.authentication.as_str() {
            "key" if !host.key_password.is_empty() => Some(host.key_password.as_str()),
            "agent" => None,
            _ if !host.password.is_empty() => Some(host.password.as_str()),
            _ => None,
        };
        let password_file = if let Some(secret) = secret {
            let path = base.join("secret");
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&path)?;
            file.write_all(secret.as_bytes())?;
            file.write_all(b"\n")?;
            Some(path)
        } else {
            None
        };

        let key_file = if host.authentication == "key" && !host.private_key.trim().is_empty() {
            let path = base.join("id_key");
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            options
                .open(&path)?
                .write_all(host.private_key.as_bytes())?;
            Some(path)
        } else {
            None
        };

        let known_hosts = known_hosts_path().with_extension("openssh");
        if let Some(parent) = known_hosts.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        drop(options.open(&known_hosts)?);
        let _ = crate::store::secure_file(&known_hosts);

        Ok(OpenSshSession {
            host: host.clone(),
            ssh_bin,
            base,
            askpass,
            control_path,
            password_file,
            key_file,
            known_hosts,
            strict: !accept_new_host_keys(),
        })
    }

    async fn exec(
        &self,
        command: &str,
        stdin: Option<&[u8]>,
        timeout: Duration,
    ) -> Result<ExecOutput> {
        let null_device = if cfg!(windows) { "NUL" } else { "/dev/null" };
        let mut child = ProcessCommand::new(&self.ssh_bin);
        child.arg("-F").arg(null_device);
        child.arg("-T");

        let otp = std::env::var_os("GOPANEL_OTP").is_some();
        let has_secret = self.password_file.is_some() || otp;
        child
            .arg("-o")
            .arg(if has_secret {
                "BatchMode=no"
            } else {
                "BatchMode=yes"
            })
            .arg("-o")
            .arg(format!(
                "UserKnownHostsFile=\"{}\"",
                self.known_hosts.display()
            ))
            .arg("-o")
            .arg(format!("GlobalKnownHostsFile={null_device}"))
            .arg("-o")
            .arg(if self.strict {
                "StrictHostKeyChecking=yes"
            } else {
                "StrictHostKeyChecking=accept-new"
            })
            .arg("-o")
            .arg("ConnectTimeout=20")
            .arg("-o")
            .arg("ConnectionAttempts=1")
            .arg("-o")
            .arg("ServerAliveInterval=30")
            .arg("-o")
            .arg("ServerAliveCountMax=3")
            .arg("-o")
            .arg("NumberOfPasswordPrompts=1")
            .arg("-o")
            .arg("ForwardAgent=no")
            .arg("-o")
            .arg("ForwardX11=no")
            .arg("-o")
            .arg("PermitLocalCommand=no")
            .arg("-o")
            .arg("ClearAllForwardings=yes")
            .arg("-o")
            .arg("LogLevel=ERROR");

        // Reuse one authenticated SSH connection across commands in this
        // session (Unix domain socket inside our mode-0700 temp directory).
        #[cfg(unix)]
        {
            child
                .arg("-o")
                .arg("ControlMaster=auto")
                .arg("-o")
                .arg(format!("ControlPath=\"{}\"", self.control_path.display()))
                .arg("-o")
                .arg("ControlPersist=60");
        }

        match self.host.authentication.as_str() {
            "key" | "agent" => {
                child
                    .arg("-o")
                    .arg("PasswordAuthentication=no")
                    .arg("-o")
                    .arg(if otp {
                        "PreferredAuthentications=publickey,keyboard-interactive"
                    } else {
                        "PreferredAuthentications=publickey"
                    });
                if let Some(key_file) = &self.key_file {
                    child.arg("-i").arg(key_file);
                    child.arg("-o").arg("IdentitiesOnly=yes");
                }
            }
            _ => {
                child
                    .arg("-o")
                    .arg("PubkeyAuthentication=no")
                    .arg("-o")
                    .arg("PreferredAuthentications=password,keyboard-interactive");
            }
        }

        child
            .arg("-p")
            .arg(self.host.port.to_string())
            .arg("--")
            .arg(format!("{}@{}", self.host.username, self.host.hostname))
            .arg(command);

        #[cfg(unix)]
        {
            child
                .env("SSH_ASKPASS", &self.askpass)
                .env("SSH_ASKPASS_REQUIRE", "force")
                .env("DISPLAY", ":0");
        }
        if let Some(password_file) = &self.password_file {
            child.env("GOPANEL_ASKPASS_FILE", password_file);
        }
        child.kill_on_drop(true);
        child
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        let mut process = child
            .spawn()
            .map_err(|e| Error::Ssh(format!("could not start OpenSSH client: {e}")))?;
        // Write stdin while concurrently collecting output (a large input and
        // a chatty command could otherwise deadlock on full pipes), and keep
        // both under the timeout.
        let stdin_pipe = process.stdin.take();
        let writer = async move {
            if let Some(mut pipe) = stdin_pipe
                && let Some(input) = stdin
            {
                pipe.write_all(input).await?;
                // Dropping the pipe closes stdin.
            }
            Ok::<(), std::io::Error>(())
        };
        let exchange = async {
            let (written, output) = tokio::join!(writer, process.wait_with_output());
            written.map_err(|e| Error::Ssh(format!("ssh stdin: {e}")))?;
            output.map_err(|e| Error::Ssh(format!("OpenSSH wait: {e}")))
        };
        let output = tokio::time::timeout(timeout, exchange)
            .await
            .map_err(|_| {
                Error::Ssh(format!(
                    "OpenSSH command timed out after {}s",
                    timeout.as_secs()
                ))
            })??;

        if output.stdout.len() + output.stderr.len() > MAX_OUTPUT {
            return Err(Error::Other(format!(
                "remote output exceeded {} bytes",
                MAX_OUTPUT
            )));
        }

        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        if !output.status.success() {
            let detail = stderr.trim();
            if detail.contains("Permission denied")
                || detail.contains("Authentication failed")
                || detail.contains("Too many authentication failures")
            {
                return Err(Error::Auth(
                    self.host.username.clone(),
                    self.host.hostname.clone(),
                ));
            }
            if detail.contains("Host key verification failed") {
                return Err(Error::Ssh(detail.to_string()));
            }
        }
        Ok(ExecOutput {
            stdout,
            stderr,
            exit_code: output.status.code().unwrap_or(255) as u32,
        })
    }
}

impl Drop for OpenSshSession {
    fn drop(&mut self) {
        #[cfg(unix)]
        if self.control_path.exists() {
            let _ = std::process::Command::new(&self.ssh_bin)
                .arg("-O")
                .arg("exit")
                .arg("-S")
                .arg(&self.control_path)
                .arg("--")
                .arg(format!("{}@{}", self.host.username, self.host.hostname))
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_known_hosts() -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "gopanel-known-hosts-{}-{}",
            std::process::id(),
            crate::exec::random_suffix()
        ))
    }

    #[test]
    fn known_host_roundtrip() {
        let path = temp_known_hosts();
        let target = "test.invalid:22";
        let fp = "SHA256:test";
        let decision = check_known_host_at(&path, target, fp, true).unwrap();
        assert!(matches!(decision, HostKeyDecision::Added));
        let decision = check_known_host_at(&path, target, fp, true).unwrap();
        assert!(matches!(decision, HostKeyDecision::Match));
        let decision = check_known_host_at(&path, target, "SHA256:other", true).unwrap();
        assert!(matches!(decision, HostKeyDecision::Mismatch(_)));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn strict_mode_rejects_unknown() {
        let path = temp_known_hosts();
        let decision =
            check_known_host_at(&path, "unknown.invalid:22", "SHA256:none", false).unwrap();
        assert!(matches!(decision, HostKeyDecision::Unknown));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn kex_mismatch_triggers_fallback_detection() {
        assert!(is_kex_mismatch(&Error::Ssh(
            "No common Kex algorithm - ours: [...], theirs: [...]".into()
        )));
        assert!(is_kex_mismatch(&Error::Ssh(
            "server offers sntrup761x25519-sha512@openssh.com".into()
        )));
        assert!(!is_kex_mismatch(&Error::Auth("u".into(), "h".into())));
    }

    #[test]
    fn kex_error_has_actionable_hint() {
        let err = russh::Error::NoCommonAlgo {
            kind: russh::AlgorithmKind::Kex,
            ours: vec!["curve25519-sha256".into()],
            theirs: vec![
                "sntrup761x25519-sha512@openssh.com".into(),
                "ext-info-s".into(),
                "kex-strict-s-v00@openssh.com".into(),
            ],
        };
        let message = map_connect_error(err).to_string();
        assert!(message.contains("sntrup761x25519-sha512"));
        assert!(message.contains("curve25519-sha256"));
        assert!(message.contains("sshd_config"));
    }

    #[test]
    fn audit_redaction_hides_credentials() {
        let sql = "mysql -e 'CREATE USER 'u'@'h' IDENTIFIED BY 'hunter2''";
        let redacted = redact_command(sql);
        assert!(!redacted.contains("hunter2"));
        assert!(redacted.contains("***"));

        let curl = "curl --user 'u:hunter2' -T /tmp/x ftp://host/x";
        assert!(!redact_command(curl).contains("hunter2"));

        let aws = "AWS_ACCESS_KEY_ID=AK AWS_SECRET_ACCESS_KEY=topsecret aws s3 cp a b";
        let redacted = redact_command(aws);
        assert!(!redacted.contains("topsecret"));

        assert_eq!(
            redact_command("echo aGVsbG8= | base64 -d > /etc/x"),
            "write_file (content redacted)"
        );
        assert!(redact_command("doveadm pw -s SHA512-CRYPT -p 'hunter2'").contains("redacted"));

        // Every occurrence is redacted, not just the first.
        let pg = "ALTER ROLE \"r\" LOGIN PASSWORD 'hunter2'; CREATE ROLE \"r\" LOGIN PASSWORD 'hunter2';";
        let redacted = redact_command(pg);
        assert!(!redacted.contains("hunter2"), "{redacted}");
        assert_eq!(redacted.matches("***").count(), 2);

        let mongo = "createUser({user:'u',pwd:'hunter2',roles:[]})";
        assert!(!redact_command(mongo).contains("hunter2"));
    }

    #[test]
    fn audit_redaction_truncates_long_commands() {
        let long = "x".repeat(5000);
        let redacted = redact_command(&long);
        assert!(redacted.chars().count() <= 4097);
        assert!(redacted.ends_with('…'));
    }

    #[tokio::test]
    async fn openssh_fallback_pipes_stdin() {
        let dir =
            std::env::temp_dir().join(format!("gopanel-fake-ssh-{}", crate::exec::random_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        // Keep known_hosts/audit files inside the temp dir: unit tests may not
        // have access to the user's real application-support directory.
        set_store_path(dir.join("test.sqlite"));
        let script = dir.join("fake-ssh.sh");
        std::fs::write(&script, "#!/bin/sh\ncat\n").unwrap();
        set_mode(&script, 0o700).unwrap();

        let host = Host::new("test", "127.0.0.1", "tester");
        let session = OpenSshSession::new_with_bin(&host, script.display().to_string())
            .expect("fallback session");
        let out = session
            .exec("ignored", Some(b"hello"), COMMAND_TIMEOUT)
            .await
            .expect("exec");
        assert_eq!(out.stdout, "hello");
        assert_eq!(out.exit_code, 0);
        drop(session);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fingerprint_is_stable() {
        let key = russh::keys::parse_public_key_base64(
            "AAAAC3NzaC1lZDI1NTE5AAAAILagOJFgwaMNhBWQINinKOXmqS4Gh5NgxgriXwdOoINJ",
        )
        .unwrap();
        let pk = PublicKeyOrCertificate::PublicKey {
            key,
            hash_alg: None,
        };
        assert_eq!(
            fingerprint_of(&pk),
            "SHA256:ldyiXa1JQakitNU5tErauu8DvWQ1dZ7aXu+rm7KQuog"
        );
    }
}
