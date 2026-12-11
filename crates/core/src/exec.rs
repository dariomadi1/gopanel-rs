use crate::error::{Error, Result};
use base64::Engine;

/// Sentinels used to demultiplex streamed remote output, matching the original panel's
/// wire protocol (`--SEPARATOR--`, `---- SEPARATOR ----`, `---VHOST SEPARATOR---`).
pub const SEPARATOR: &str = "--SEPARATOR--";
pub const FILE_SEPARATOR: &str = "---- SEPARATOR ----";
pub const VHOST_SEPARATOR: &str = "---VHOST SEPARATOR---";

/// Quote `s` as a single POSIX shell word.
///
/// This is the only quoting primitive that should be used when interpolating
/// values into a command. The `'\''` idiom closes the quote, inserts an escaped
/// quote, and reopens it, so the value can contain arbitrary characters.
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExecOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: u32,
}

impl ExecOutput {
    pub fn ok(&self) -> bool {
        self.exit_code == 0
    }

    /// Best available error detail. Some commands redirect stderr into stdout
    /// (`2>&1`), so fall back to stdout when stderr is empty.
    pub fn detail(&self) -> String {
        if !self.stderr.trim().is_empty() {
            self.stderr.trim().to_string()
        } else {
            self.stdout.trim().to_string()
        }
    }

    /// Split stdout on a sentinel, trimming surrounding whitespace and dropping
    /// empty fragments (the original panel's block-parsing convention).
    pub fn split_by(&self, sentinel: &str) -> Vec<String> {
        self.stdout
            .split(sentinel)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    }

    /// Decode the first base64 payload found between two identical sentinels.
    /// RemotePanel base64-encodes file contents (`base64 -w 0`) to survive transfer.
    pub fn decode_base64_block(&self, sentinel: &str) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.decode_base64_bytes(sentinel)?).to_string())
    }

    /// Decode a base64 block as raw bytes (for downloads and binary files).
    pub fn decode_base64_bytes(&self, sentinel: &str) -> Result<Vec<u8>> {
        let blocks = self.split_by(sentinel);
        if blocks.is_empty() {
            return Err(Error::NotFound(
                "remote output did not contain a base64 block".into(),
            ));
        }
        let b64: String = blocks.concat().split_whitespace().collect();
        base64::engine::general_purpose::STANDARD
            .decode(b64.as_bytes())
            .map_err(|e| Error::Other(format!("base64 decode failed: {e}")))
    }
}

/// Builds shell command strings the way RemotePanel does, including the
/// `sudo -S` privilege-escalation wrapper (password read from stdin).
#[derive(Debug, Clone, Default)]
pub struct CommandBuilder {
    pub sudo: bool,
    /// Run as this user via `sudo -u` (e.g. `postgres`).
    pub run_as: Option<String>,
}

impl CommandBuilder {
    pub fn new() -> Self {
        CommandBuilder {
            sudo: true,
            run_as: None,
        }
    }

    pub fn unprivileged() -> Self {
        CommandBuilder {
            sudo: false,
            run_as: None,
        }
    }

    pub fn as_user(mut self, user: impl Into<String>) -> Self {
        self.run_as = Some(user.into());
        self.sudo = true;
        self
    }

    /// Wrap `inner` in the RemotePanel `sudo -S ... bash -c '...'` form.
    ///
    /// The inner script is single-quoted as a whole. This is essential: the
    /// remote login shell parses the generated command first, and an unquoted
    /// `$`, backtick, or unbalanced quote would otherwise be expanded there
    /// before `sudo` (and thus before the intended inner shell) runs.
    pub fn wrap(&self, inner: &str) -> String {
        if !self.sudo {
            return inner.to_string();
        }
        let script = sh_quote(inner);
        match &self.run_as {
            // `-p ''` keeps sudo's "[sudo] password for …:" prompt out of
            // stderr, so error details show the command's own message.
            Some(u) => format!("sudo -S -p '' -u {} /bin/bash -c {script}", sh_quote(u)),
            None => format!("sudo -S -p '' /bin/bash -c {script}"),
        }
    }

    /// Read a remote file, base64-encoded between sentinels for safe transport.
    ///
    /// Returns an unwrapped command; callers run it through `SshSession::sudo`.
    pub fn read_file(&self, path: &str) -> String {
        format!(
            "echo {}; base64 -w 0 {}; echo {}",
            sh_quote(FILE_SEPARATOR),
            sh_quote(path),
            sh_quote(FILE_SEPARATOR)
        )
    }

    /// Write content to a remote file atomically via a base64-decoding stdin
    /// pipe. Returns an **unwrapped** command; callers run it through
    /// `SshSession::sudo`, which applies the sudo wrapper exactly once.
    ///
    /// The content is written to a sibling temp file with `0600` permissions,
    /// chmodded to `mode`, then renamed over the destination. If the write
    /// fails, the temp file is removed.
    pub fn write_file(&self, path: &str, content: &str) -> String {
        self.write_file_mode(path, content, 0o644)
    }

    /// Like [`Self::write_file`], with an explicit final permission mode.
    pub fn write_file_mode(&self, path: &str, content: &str, mode: u32) -> String {
        let b64 = base64::engine::general_purpose::STANDARD.encode(content.as_bytes());
        format!(
            "p={path}; umask 077; t=$(mktemp \"$p.XXXXXX\") || exit 1; \
             echo {b64} | base64 -d > \"$t\" \
             && chmod {mode:o} \"$t\" && mv -f \"$t\" \"$p\"; \
             rc=$?; rm -f \"$t\"; exit $rc",
            b64 = sh_quote(&b64),
            mode = mode,
            path = sh_quote(path),
        )
    }

    /// Read a directory listing delimited by the block separator.
    pub fn list_dir(&self, path: &str) -> String {
        format!(
            "echo {}; ls -1a {}; echo {}",
            sh_quote(FILE_SEPARATOR),
            sh_quote(path),
            sh_quote(FILE_SEPARATOR)
        )
    }
}

/// A cryptographically random suffix for temp paths and filenames.
pub fn random_suffix() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// Convenience: the exact `sudo -S` invocation used for a one-off command.
pub fn sudo_command(command: &str) -> String {
    CommandBuilder::new().wrap(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_with_sudo() {
        assert_eq!(
            sudo_command("service apache2 restart"),
            "sudo -S -p '' /bin/bash -c 'service apache2 restart'"
        );
        assert_eq!(
            CommandBuilder::new().as_user("postgres").wrap("psql -l"),
            "sudo -S -p '' -u 'postgres' /bin/bash -c 'psql -l'"
        );
    }

    #[test]
    fn wrap_quotes_payloads_instead_of_expanding_them() {
        let wrapped = CommandBuilder::new().wrap("echo '$(id)' `id`");
        // The whole script is a single-quoted argument, so the outer shell
        // cannot expand the payloads.
        assert!(wrapped.starts_with("sudo -S -p '' /bin/bash -c '"));
        assert!(wrapped.ends_with('\''));
        assert!(!wrapped.contains("\"echo"));

        assert_eq!(sh_quote("a'b"), r"'a'\''b'");
        assert_eq!(sh_quote(""), "''");
    }

    #[cfg(unix)]
    #[test]
    fn outer_shell_does_not_expand_the_wrapped_script() {
        let inner = "printf '%s' \"$S\"";
        let wrapped = CommandBuilder::new().wrap(inner);
        // Replace the sudo invocation with a printer: the remaining argument
        // is exactly the single-quoted script. If wrapping were unsafe, the
        // outer shell would expand `$S` here.
        let simulated = wrapped.replacen("sudo -S -p '' /bin/bash -c ", "printf '%s\\n' ", 1);
        let output = std::process::Command::new("sh")
            .arg("-c")
            .arg(&simulated)
            .output()
            .expect("run sh");
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            format!("{inner}\n")
        );
    }

    #[cfg(unix)]
    #[test]
    fn inner_shell_still_expands_variables() {
        let inner = "S=hello; printf '%s' \"$S\"";
        let wrapped = CommandBuilder::new().wrap(inner);
        let simulated = wrapped.replacen("sudo -S -p '' /bin/bash -c ", "bash -c ", 1);
        let output = std::process::Command::new("sh")
            .arg("-c")
            .arg(&simulated)
            .output()
            .expect("run sh");
        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout), "hello");
    }

    #[test]
    fn write_file_is_unwrapped_and_atomic() {
        let cmd = CommandBuilder::new().write_file("/etc/nginx/sites-available/a b", "hello");
        assert!(
            !cmd.starts_with("sudo"),
            "write_file must be wrapped by the caller"
        );
        assert!(cmd.contains("base64 -d"));
        assert!(cmd.contains("mktemp"));
        assert!(cmd.contains("chmod 644"));
        assert!(cmd.contains("mv -f"));
        assert!(cmd.contains("'/etc/nginx/sites-available/a b'"));
    }

    #[test]
    fn splits_and_decodes() {
        let b64 = base64::engine::general_purpose::STANDARD.encode(b"<VirtualHost/>");
        let out = ExecOutput {
            stdout: format!("{FILE_SEPARATOR}\n{b64}\n{FILE_SEPARATOR}"),
            stderr: String::new(),
            exit_code: 0,
        };
        assert_eq!(
            out.decode_base64_block(FILE_SEPARATOR).unwrap(),
            "<VirtualHost/>"
        );
    }

    #[test]
    fn empty_block_is_an_error() {
        let out = ExecOutput {
            stdout: format!("{FILE_SEPARATOR}\n{FILE_SEPARATOR}"),
            stderr: String::new(),
            exit_code: 1,
        };
        assert!(out.decode_base64_block(FILE_SEPARATOR).is_err());
    }

    #[test]
    fn detail_falls_back_to_stdout() {
        let out = ExecOutput {
            stdout: "boom".into(),
            stderr: String::new(),
            exit_code: 1,
        };
        assert_eq!(out.detail(), "boom");
    }
}
