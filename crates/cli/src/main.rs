#![deny(unsafe_code)]

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use gopanel_core::service::installers::ServiceId;
use gopanel_core::service::{self, ServiceKind, backup::Destination, scripts::ScriptsClient};
use gopanel_core::{Host, SshSession, Store, export};
use std::io::IsTerminal;
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "remotepanel",
    version,
    about = "RemotePanel — portable SSH server control panel"
)]
struct Cli {
    /// Path to the SQLite store (defaults to the per-user data dir).
    #[arg(long, global = true, env = "REMOTEPANEL_DB")]
    db: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Manage managed servers.
    Server {
        #[command(subcommand)]
        cmd: ServerCmd,
    },
    /// Run an arbitrary command on a server.
    Exec {
        /// Server name or key.
        server: String,
        /// Command to run (passed to the remote shell).
        #[arg(trailing_var_arg = true, required = true)]
        command: Vec<String>,
    },
    /// System information and OS detection.
    System {
        server: String,
        #[command(subcommand)]
        cmd: SystemCmd,
    },
    /// Apache virtual hosts.
    Apache {
        server: String,
        #[command(subcommand)]
        cmd: VhostCmd,
    },
    /// Nginx server blocks.
    Nginx {
        server: String,
        #[command(subcommand)]
        cmd: VhostCmd,
    },
    /// MySQL / MariaDB databases and users.
    Mysql {
        server: String,
        #[command(subcommand)]
        cmd: MysqlCmd,
    },
    /// PHP / PHP-FPM.
    Php {
        server: String,
        #[command(subcommand)]
        cmd: PhpCmd,
    },
    /// PostgreSQL.
    Postgres {
        server: String,
        #[command(subcommand)]
        cmd: PgCmd,
    },
    /// Postfix mail.
    Postfix {
        server: String,
        #[command(subcommand)]
        cmd: PostfixCmd,
    },
    /// Crontab tasks.
    Cron {
        server: String,
        #[command(subcommand)]
        cmd: CronCmd,
    },
    /// Pure-FTPd accounts.
    Ftp {
        server: String,
        #[command(subcommand)]
        cmd: FtpCmd,
    },
    /// MongoDB.
    Mongo {
        server: String,
        #[command(subcommand)]
        cmd: MongoCmd,
    },
    /// Firewall (CSF, UFW, or firewalld).
    Firewall {
        server: String,
        #[command(subcommand)]
        cmd: FirewallCmd,
    },
    /// Fail2ban.
    Fail2ban {
        server: String,
        #[command(subcommand)]
        cmd: Fail2banCmd,
    },
    /// SSL certificates (Let's Encrypt / certbot).
    Ssl {
        server: String,
        #[command(subcommand)]
        cmd: SslCmd,
    },
    /// Docker containers.
    Docker {
        server: String,
        #[command(subcommand)]
        cmd: DockerCmd,
    },
    /// Backups (local / FTP / S3) and scheduling.
    Backup {
        server: String,
        #[command(subcommand)]
        cmd: BackupCmd,
    },
    /// Community scripts (configurable mirror or local catalog).
    Scripts {
        /// API base URL or a local catalog JSON file.
        #[arg(long, env = "REMOTEPANEL_SCRIPTS_BASE")]
        base: Option<String>,
        #[command(subcommand)]
        cmd: ScriptsCmd,
    },
    /// Third-party software installers.
    Install {
        server: String,
        #[command(subcommand)]
        cmd: InstallCmd,
    },
    /// Varnish cache.
    Varnish {
        server: String,
        #[command(subcommand)]
        cmd: VarnishCmd,
    },
    /// /etc/hosts entries.
    Hosts {
        server: String,
        #[command(subcommand)]
        cmd: HostsCmd,
    },
    /// DNS nameservers (resolv.conf).
    Dns {
        server: String,
        #[command(subcommand)]
        cmd: DnsCmd,
    },
    /// Recent command history from the local database.
    Logs {
        /// Restrict to one managed server.
        #[arg(long)]
        server: Option<String>,
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// List the services this tool can manage.
    Services,
    /// Import servers from a .remotepanel file.
    Import { file: PathBuf },
    /// Export all servers to a .remotepanel file.
    Export { file: PathBuf },
}

#[derive(Subcommand)]
enum ServerCmd {
    /// Add a new server.
    Add {
        name: String,
        hostname: String,
        #[arg(short, long, default_value = "root")]
        user: String,
        #[arg(short, long, default_value_t = 22)]
        port: u16,
        #[arg(long, value_enum)]
        auth: Option<Auth>,
        /// Password (omit to be prompted). Prefer the prompt over argv.
        #[arg(long, conflicts_with = "password_stdin")]
        password: Option<String>,
        /// Read the SSH password from stdin (one line).
        #[arg(long)]
        password_stdin: bool,
        /// Path to a private key file (for --auth key).
        #[arg(long)]
        key: Option<PathBuf>,
        /// Passphrase for an encrypted private key.
        #[arg(long)]
        key_password: Option<String>,
        /// Password used for sudo. Falls back to the SSH password when omitted.
        #[arg(long)]
        sudo_password: Option<String>,
        /// Resolve HOSTNAME through ~/.ssh/config (HostName/User/Port/IdentityFile).
        #[arg(long)]
        ssh_config: bool,
    },
    /// List configured servers.
    List,
    /// Show a server's details.
    Show { server: String },
    /// Remove a server.
    Remove { server: String },
    /// Connect and verify credentials.
    Test { server: String },
}

#[derive(Copy, Clone, ValueEnum)]
enum Auth {
    Password,
    Key,
    Agent,
}

#[derive(Subcommand)]
enum SystemCmd {
    /// Print a dashboard snapshot (hostname, uptime, memory, disk).
    Info,
    /// Detect and print the operating system and update the stored host.
    Os,
    /// List pending package updates.
    Updates,
    /// Apply all pending package updates.
    Upgrade,
    /// Check whether a reboot is pending.
    RebootRequired,
}

#[derive(Subcommand)]
enum VhostCmd {
    /// List virtual hosts.
    List,
    /// Print a virtual host's configuration.
    Show { name: String },
    /// Create or overwrite a virtual host from a local file.
    Create {
        name: String,
        #[arg(long)]
        from_file: PathBuf,
    },
    /// Enable a virtual host.
    Enable { name: String },
    /// Disable a virtual host.
    Disable { name: String },
    /// Validate the web server configuration.
    Test,
    /// Restart the web server.
    Restart,
}

#[derive(Subcommand)]
enum MysqlCmd {
    /// List databases.
    Databases,
    /// Create a database.
    CreateDb {
        name: String,
        #[arg(long, default_value = "utf8mb4")]
        charset: String,
    },
    /// Drop a database.
    DropDb { name: String },
    /// List users.
    Users,
    /// Create a user.
    CreateUser {
        user: String,
        #[arg(long, default_value = "%")]
        host: String,
        /// Password (omit to be prompted).
        #[arg(long)]
        password: Option<String>,
    },
    /// Grant all privileges on a database to a user.
    Grant {
        user: String,
        #[arg(long, default_value = "%")]
        host: String,
        #[arg(long)]
        db: String,
    },
}

#[derive(Subcommand)]
enum PhpCmd {
    /// List installed PHP versions.
    Versions,
    /// Read a php.ini directive.
    Get {
        version: String,
        key: String,
        #[arg(long, default_value = "fpm")]
        sapi: String,
    },
    /// Set a php.ini directive.
    Set {
        version: String,
        key: String,
        value: String,
        #[arg(long, default_value = "fpm")]
        sapi: String,
    },
    /// List PHP-FPM pools.
    Pools { version: String },
    /// Restart PHP-FPM.
    Restart { version: String },
}

#[derive(Subcommand)]
enum PgCmd {
    /// List databases.
    Databases,
    /// List roles.
    Roles,
    /// Create a database.
    CreateDb {
        name: String,
        #[arg(long)]
        owner: Option<String>,
    },
    /// Drop a database.
    DropDb { name: String },
    /// Create a login role.
    CreateRole {
        name: String,
        /// Password (omit to be prompted).
        #[arg(long)]
        password: Option<String>,
    },
    /// Grant all privileges on a database to a role.
    Grant {
        db: String,
        #[arg(long)]
        role: String,
    },
}

#[derive(Subcommand)]
enum PostfixCmd {
    /// List virtual domains.
    Domains,
    /// Add a virtual domain.
    AddDomain { domain: String },
    /// List virtual mailboxes.
    Mailboxes,
    /// Add a virtual mailbox.
    AddMailbox {
        email: String,
        /// Password (omit to be prompted).
        #[arg(long)]
        password: Option<String>,
    },
    /// List virtual aliases.
    Aliases,
    /// Add a virtual alias.
    AddAlias { from: String, to: String },
    /// Reload Postfix.
    Reload,
}

#[derive(Subcommand)]
enum CronCmd {
    /// List accounts with a crontab.
    Users,
    /// List a user's jobs.
    List { user: String },
    /// Add a job.
    Add {
        user: String,
        schedule: String,
        #[arg(trailing_var_arg = true, required = true)]
        command: Vec<String>,
    },
    /// Remove jobs matching a substring.
    Remove { user: String, needle: String },
}

#[derive(Subcommand)]
enum FtpCmd {
    /// List FTP accounts.
    List,
    /// Add an FTP account.
    Add {
        user: String,
        #[arg(long)]
        uid: u32,
        #[arg(long)]
        gid: u32,
        #[arg(long)]
        home: String,
        /// Password (omit to be prompted).
        #[arg(long)]
        password: Option<String>,
    },
    /// Delete an FTP account.
    Delete { user: String },
    /// Change an FTP password.
    Passwd {
        user: String,
        /// Password (omit to be prompted).
        #[arg(long)]
        password: Option<String>,
    },
}

#[derive(Subcommand)]
enum MongoCmd {
    /// List databases.
    Databases,
    /// List users.
    Users,
    /// Drop a database.
    DropDb { name: String },
}

#[derive(Subcommand)]
enum FirewallCmd {
    /// Allow an address.
    Allow { ip: String },
    /// Deny an address.
    Deny { ip: String },
    /// Remove an allow entry.
    Unallow { ip: String },
    /// Remove a deny entry.
    Undeny { ip: String },
    /// List allowed addresses.
    Allowed,
    /// List denied addresses.
    Denied,
    /// Reload CSF.
    Reload,
}

#[derive(Subcommand)]
enum Fail2banCmd {
    /// List jails.
    Jails,
    /// Show a jail's status.
    Status { jail: String },
    /// Ban an address in a jail.
    Ban { jail: String, ip: String },
    /// Unban an address in a jail.
    Unban { jail: String, ip: String },
}

#[derive(Subcommand)]
enum SslCmd {
    /// List certificates.
    List,
    /// Issue a certificate for one or more domains.
    Issue {
        domains: Vec<String>,
        #[arg(long)]
        email: String,
        #[arg(long, default_value = "nginx")]
        webserver: String,
    },
    /// Renew certificates.
    Renew {
        #[arg(long, default_value = "nginx")]
        webserver: String,
    },
    /// Revoke and delete a certificate lineage.
    Revoke { name: String },
}

#[derive(Subcommand)]
enum DockerCmd {
    /// List containers.
    Ps,
    /// List images.
    Images,
    /// Start a container.
    Start { name: String },
    /// Stop a container.
    Stop { name: String },
    /// Restart a container.
    Restart { name: String },
    /// Remove a container.
    Remove { name: String },
}

#[derive(clap::Args)]
struct DestArgs {
    /// Copy the archive to this directory on the server.
    #[arg(long)]
    local: Option<String>,
    /// FTP server hostname.
    #[arg(long)]
    ftp_host: Option<String>,
    #[arg(long, default_value_t = 21)]
    ftp_port: u16,
    #[arg(long)]
    ftp_user: Option<String>,
    #[arg(long)]
    ftp_password: Option<String>,
    #[arg(long, default_value = "/")]
    ftp_dir: String,
    /// S3 bucket.
    #[arg(long)]
    s3_bucket: Option<String>,
    #[arg(long, default_value = "us-east-1")]
    region: String,
    #[arg(long)]
    access_key: Option<String>,
    #[arg(long)]
    secret_key: Option<String>,
}

impl DestArgs {
    fn build(&self) -> Result<Destination> {
        if let Some(path) = &self.local {
            return Ok(Destination::Local { path: path.clone() });
        }
        if let Some(host) = &self.ftp_host {
            return Ok(Destination::Ftp {
                host: host.clone(),
                port: self.ftp_port,
                user: self
                    .ftp_user
                    .clone()
                    .context("--ftp-user is required with --ftp-host")?,
                password: self
                    .ftp_password
                    .clone()
                    .context("--ftp-password is required with --ftp-host")?,
                dir: self.ftp_dir.clone(),
            });
        }
        if let Some(bucket) = &self.s3_bucket {
            return Ok(Destination::S3 {
                bucket: bucket.clone(),
                access_key: self
                    .access_key
                    .clone()
                    .context("--access-key is required with --s3-bucket")?,
                secret_key: self
                    .secret_key
                    .clone()
                    .context("--secret-key is required with --s3-bucket")?,
                region: self.region.clone(),
            });
        }
        bail!("specify a destination: --local, --ftp-host, or --s3-bucket");
    }
}

#[derive(Subcommand)]
enum BackupCmd {
    /// Run a one-shot backup.
    Run {
        #[arg(long)]
        name: String,
        #[arg(long, value_delimiter = ',', required = true)]
        paths: Vec<String>,
        #[command(flatten)]
        dest: DestArgs,
    },
    /// Install a script + root cron job for recurring backups.
    Schedule {
        #[arg(long)]
        name: String,
        /// Cron expression, e.g. "0 3 * * *".
        #[arg(long)]
        schedule: String,
        #[arg(long, value_delimiter = ',', required = true)]
        paths: Vec<String>,
        #[command(flatten)]
        dest: DestArgs,
    },
    /// List local backup archives, newest first.
    ListLocal { dir: String },
    /// Delete all but the newest N local backup archives.
    PruneLocal {
        dir: String,
        #[arg(long, default_value_t = 7)]
        keep: usize,
    },
    /// Restore a local archive (overwrites existing files).
    RestoreLocal {
        archive: String,
        #[arg(long, default_value = "/")]
        target: String,
    },
}

#[derive(Subcommand)]
enum ScriptsCmd {
    /// List the community script catalog.
    List,
    /// Submit a script for review.
    Submit {
        #[arg(long)]
        title: String,
        /// File containing the script content (also accepted via stdin).
        #[arg(long)]
        content_file: Option<PathBuf>,
        #[arg(long, default_value = "")]
        notes: String,
        #[arg(long)]
        sender_email: String,
        #[arg(long)]
        sender_name: String,
        #[arg(long, default_value = "linux")]
        os_key: String,
        #[arg(long, default_value = "")]
        os_ver: String,
        #[arg(long, default_value = "apache_nginx")]
        ws_name: String,
    },
    /// Vote a script up (or down with --down).
    Thumbs {
        public_id: String,
        #[arg(long)]
        down: bool,
    },
    /// Increment a script's download counter.
    Downloads { public_id: String },
    /// Download a catalog script onto a server and optionally run it.
    Deploy {
        server: String,
        public_id: String,
        #[arg(long)]
        path: String,
        #[arg(long)]
        run: bool,
    },
}

#[derive(Subcommand)]
enum InstallCmd {
    /// Install phpMyAdmin from the distro repository.
    Phpmyadmin {
        #[arg(long, default_value = "apache")]
        webserver: String,
    },
    /// Install Roundcube into a web root.
    Roundcube {
        #[arg(long)]
        webroot: String,
        #[arg(long, default_value = "1.6.11")]
        version: String,
    },
    /// Install WP-CLI.
    WpCli,
    /// Install one or more distribution packages.
    Package {
        #[arg(long, value_delimiter = ',', required = true)]
        packages: Vec<String>,
    },
    /// Install dashboard services by id (apache, mysql, php, certbot, ...).
    Service {
        #[arg(long, value_delimiter = ',', required = true)]
        services: Vec<String>,
    },
}

#[derive(Subcommand)]
enum VarnishCmd {
    /// Show service status.
    Status,
    /// Show the Varnish version.
    Version,
    /// List backends.
    Backends,
    /// Purge the entire cache.
    Purge,
    /// Restart Varnish.
    Restart,
}

#[derive(Subcommand)]
enum HostsCmd {
    /// List host entries.
    List,
    /// Add a host entry.
    Add { ip: String, hostname: String },
    /// Remove entries for a hostname.
    Remove { hostname: String },
}

#[derive(Subcommand)]
enum DnsCmd {
    /// List nameservers.
    List,
    /// Add a nameserver.
    Add { ip: String },
    /// Remove a nameserver.
    Remove { ip: String },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let db_path = cli
        .db
        .clone()
        .or_else(|| std::env::var("GOPANEL_DB").ok().map(PathBuf::from))
        .unwrap_or_else(Store::default_path);
    let store = Store::open(&db_path)?;
    gopanel_core::ssh::set_store_path(&db_path);

    match cli.command {
        Command::Server { cmd } => handle_server(&store, cmd).await,
        Command::Exec { server, command } => {
            let host = resolve(&store, &server)?;
            let mut s = open_session(&host).await?;
            let out = s.exec(&command.join(" ")).await;
            s.disconnect().await;
            drop(s);
            let out = out?;
            print!("{}", out.stdout);
            eprint!("{}", out.stderr);
            if !out.ok() {
                std::process::exit(out.exit_code as i32);
            }
            Ok(())
        }
        Command::System { server, cmd } => handle_system(&store, &server, cmd).await,
        Command::Apache { server, cmd } => handle_vhost(&store, &server, cmd, true).await,
        Command::Nginx { server, cmd } => handle_vhost(&store, &server, cmd, false).await,
        Command::Mysql { server, cmd } => handle_mysql(&store, &server, cmd).await,
        Command::Php { server, cmd } => handle_php(&store, &server, cmd).await,
        Command::Postgres { server, cmd } => handle_postgres(&store, &server, cmd).await,
        Command::Postfix { server, cmd } => handle_postfix(&store, &server, cmd).await,
        Command::Cron { server, cmd } => handle_cron(&store, &server, cmd).await,
        Command::Ftp { server, cmd } => handle_ftp(&store, &server, cmd).await,
        Command::Mongo { server, cmd } => handle_mongo(&store, &server, cmd).await,
        Command::Firewall { server, cmd } => handle_firewall(&store, &server, cmd).await,
        Command::Fail2ban { server, cmd } => handle_fail2ban(&store, &server, cmd).await,
        Command::Ssl { server, cmd } => handle_ssl(&store, &server, cmd).await,
        Command::Docker { server, cmd } => handle_docker(&store, &server, cmd).await,
        Command::Backup { server, cmd } => handle_backup(&store, &server, cmd).await,
        Command::Scripts { base, cmd } => handle_scripts(&store, base, cmd).await,
        Command::Install { server, cmd } => handle_install(&store, &server, cmd).await,
        Command::Varnish { server, cmd } => handle_varnish(&store, &server, cmd).await,
        Command::Hosts { server, cmd } => handle_hosts(&store, &server, cmd).await,
        Command::Dns { server, cmd } => handle_dns(&store, &server, cmd).await,
        Command::Logs { server, limit } => {
            let entries = match server {
                Some(name) => {
                    let host = resolve(&store, &name)?;
                    store.recent_logs(&host.key, limit)?
                }
                None => store.recent_logs_all(limit)?,
            };
            if entries.is_empty() {
                println!("No log entries.");
            }
            for e in entries {
                let when = chrono::DateTime::from_timestamp(e.date, 0)
                    .map(|dt| dt.format("%Y-%m-%d %H:%M:%S UTC").to_string())
                    .unwrap_or_else(|| e.date.to_string());
                println!("{when}  {:<24} {}", e.server_key, e.command);
            }
            Ok(())
        }
        Command::Services => {
            for s in ServiceKind::ALL {
                println!("{:<12} {}", s.id(), s.display());
            }
            Ok(())
        }
        Command::Import { file } => {
            let hosts = export::load_bundle(&file)?;
            store.import_hosts(&hosts)?;
            println!("Imported {} server(s).", hosts.len());
            Ok(())
        }
        Command::Export { file } => {
            let hosts = store.list_hosts()?;
            export::save_bundle(&file, &hosts)?;
            println!("Exported {} server(s) to {}.", hosts.len(), file.display());
            Ok(())
        }
    }
}

async fn handle_server(store: &Store, cmd: ServerCmd) -> Result<()> {
    match cmd {
        ServerCmd::Add {
            name,
            hostname,
            user,
            port,
            auth,
            password,
            password_stdin,
            key,
            key_password,
            sudo_password,
            ssh_config,
        } => {
            let mut hostname = hostname;
            let mut user = user;
            let mut port = port;
            let mut key = key;
            if ssh_config {
                let entry = gopanel_core::ssh_config::lookup(&hostname).with_context(|| {
                    format!(
                        "no matching Host entry for '{hostname}' in {}",
                        gopanel_core::ssh_config::config_path().display()
                    )
                })?;
                if let Some(value) = entry.hostname {
                    hostname = value;
                }
                if let Some(value) = entry.user {
                    user = value;
                }
                if let Some(value) = entry.port {
                    port = value;
                }
                if key.is_none() {
                    key = entry.identity_file;
                }
            }
            let auth = auth.unwrap_or_else(|| {
                if key.is_some() {
                    Auth::Key
                } else {
                    Auth::Password
                }
            });
            if !(service::is_safe_domain(&hostname) || service::is_ip(&hostname)) {
                bail!("invalid hostname: {hostname}");
            }
            if !service::is_safe_token(&user) {
                bail!("invalid username: {user}");
            }
            let mut host = Host::new(&name, &hostname, &user);
            host.port = port;
            host.authentication = match auth {
                Auth::Password => "password".into(),
                Auth::Key => "key".into(),
                Auth::Agent => "agent".into(),
            };
            host.key_password = key_password.unwrap_or_default();
            host.sudo_password = sudo_password.unwrap_or_default();
            match auth {
                Auth::Password => {
                    host.password = if password_stdin {
                        let mut line = String::new();
                        std::io::stdin()
                            .read_line(&mut line)
                            .context("reading password from stdin")?;
                        line.trim_end_matches(['\r', '\n']).to_string()
                    } else {
                        match password {
                            Some(p) => p,
                            None => rpassword::prompt_password(format!(
                                "Password for {user}@{hostname}: "
                            ))?,
                        }
                    };
                }
                Auth::Key => {
                    let path = key.context("--key is required for key authentication")?;
                    host.private_key = std::fs::read_to_string(&path)
                        .with_context(|| format!("reading key {}", path.display()))?;
                    if host.sudo_password.is_empty() && std::io::stdin().is_terminal() {
                        // Key auth does not imply a sudo password. Prompt so
                        // privileged operations do not fail with a blank input.
                        // In a non-interactive script, leave it empty and rely
                        // on NOPASSWD or --sudo-password.
                        host.sudo_password = rpassword::prompt_password(
                            "sudo password for this host (blank for NOPASSWD): ",
                        )?;
                    }
                }
                Auth::Agent => {
                    if host.sudo_password.is_empty() && std::io::stdin().is_terminal() {
                        host.sudo_password = rpassword::prompt_password(
                            "sudo password for this host (blank for NOPASSWD): ",
                        )?;
                    }
                }
            }
            store.upsert_host(&host)?;
            println!("Added server '{}' (key {}).", host.name, host.key);
            Ok(())
        }
        ServerCmd::List => {
            let hosts = store.list_hosts()?;
            if hosts.is_empty() {
                println!("No servers configured.");
                return Ok(());
            }
            println!(
                "{:<20} {:<28} {:<6} {:<10} SERVICES",
                "NAME", "HOST", "PORT", "AUTH"
            );
            for h in hosts {
                println!(
                    "{:<20} {:<28} {:<6} {:<10} {}",
                    h.name, h.hostname, h.port, h.authentication, h.configured_services
                );
            }
            Ok(())
        }
        ServerCmd::Show { server } => {
            let h = resolve(store, &server)?;
            println!("{}", serde_json::to_string_pretty(&redact(&h))?);
            Ok(())
        }
        ServerCmd::Remove { server } => {
            let h = resolve(store, &server)?;
            if store.delete_host(&h.key)? {
                println!("Removed '{}'.", h.name);
            }
            Ok(())
        }
        ServerCmd::Test { server } => {
            let h = resolve(store, &server)?;
            let mut s = open_session(&h).await?;
            let out = s.exec("echo ok").await?;
            let sudo = s.sudo("true").await;
            s.disconnect().await;
            if !out.ok() {
                bail!("connection test failed: {}", out.detail());
            }
            match sudo {
                Ok(out) if out.ok() => {
                    println!("Connected to '{}' successfully; sudo works.", h.name);
                    Ok(())
                }
                Ok(out) => bail!("connected, but sudo failed: {}", out.detail()),
                Err(err) => bail!("connected, but sudo failed: {err}"),
            }
        }
    }
}

async fn handle_system(store: &Store, server: &str, cmd: SystemCmd) -> Result<()> {
    let host = resolve(store, server)?;
    let mut session = open_session(&host).await?;
    match cmd {
        SystemCmd::Info => {
            let info = service::system::info(&mut session).await?;
            println!("Hostname : {}", info.hostname);
            println!("OS       : {}", info.os);
            println!("Kernel   : {}", info.kernel);
            println!("Server IP: {}", info.ip);
            println!("Uptime   : {}", info.uptime);
            println!("Load     : {}", info.load);
            println!("CPU      : {}% ({} cores)", info.cpu_percent, info.cores);
            println!("Memory   : {} ({}%)", info.memory, info.memory_percent);
            println!(
                "Disk     : {} ({}%, {} free)",
                info.disk, info.disk_percent, info.disk_free
            );
        }
        SystemCmd::Os => {
            let os = service::system::detect_os(&mut session).await?;
            println!("{}", serde_json::to_string_pretty(&os)?);
            let mut updated = host.clone();
            updated.operating_system = os.name.clone();
            updated.operating_system_key = os.release_id.clone();
            updated.operating_system_version = os.release_version_id.clone();
            updated.operating_system_arch = os.arch.clone();
            store.upsert_host(&updated)?;
        }
        SystemCmd::Updates => {
            let updates = service::system::list_updates(&mut session).await?;
            if updates.is_empty() {
                println!("System is up to date.");
            } else {
                for u in updates {
                    println!("{u}");
                }
            }
        }
        SystemCmd::Upgrade => {
            let out = service::system::upgrade(&mut session).await?;
            print!("{out}");
            println!("Upgrade complete.");
        }
        SystemCmd::RebootRequired => {
            let needed = service::system::reboot_required(&mut session).await?;
            println!(
                "{}",
                if needed {
                    "reboot required"
                } else {
                    "no reboot required"
                }
            );
        }
    }
    session.disconnect().await;
    Ok(())
}

async fn handle_vhost(store: &Store, server: &str, cmd: VhostCmd, apache: bool) -> Result<()> {
    let host = resolve(store, server)?;
    let mut session = open_session(&host).await?;
    let result = async {
        match cmd {
            VhostCmd::List => {
                let list = if apache {
                    service::apache::list_vhosts(&mut session).await?
                } else {
                    service::nginx::list_vhosts(&mut session).await?
                };
                for v in list {
                    println!("{v}");
                }
            }
            VhostCmd::Show { name } => {
                let content = if apache {
                    service::apache::read_vhost(&mut session, &name).await?
                } else {
                    service::nginx::read_vhost(&mut session, &name).await?
                };
                print!("{content}");
            }
            VhostCmd::Create { name, from_file } => {
                let content = std::fs::read_to_string(&from_file)?;
                if apache {
                    service::apache::write_vhost(&mut session, &name, &content).await?;
                } else {
                    service::nginx::write_vhost(&mut session, &name, &content).await?;
                }
                println!("Wrote {name}.");
            }
            VhostCmd::Enable { name } => {
                if apache {
                    service::apache::enable_vhost(&mut session, &name).await?;
                } else {
                    service::nginx::enable_vhost(&mut session, &name).await?;
                }
                println!("Enabled {name}.");
            }
            VhostCmd::Disable { name } => {
                if apache {
                    service::apache::disable_vhost(&mut session, &name).await?;
                } else {
                    service::nginx::disable_vhost(&mut session, &name).await?;
                }
                println!("Disabled {name}.");
            }
            VhostCmd::Test => {
                let output = if apache {
                    service::apache::test_config(&mut session).await?
                } else {
                    service::nginx::test_config(&mut session).await?
                };
                print!("{output}");
                println!("Configuration OK.");
            }
            VhostCmd::Restart => {
                if apache {
                    service::apache::restart(&mut session).await?;
                } else {
                    service::nginx::restart(&mut session).await?;
                }
                println!("Restarted.");
            }
        }
        Ok(())
    }
    .await;
    session.disconnect().await;
    result
}

async fn handle_mysql(store: &Store, server: &str, cmd: MysqlCmd) -> Result<()> {
    let host = resolve(store, server)?;
    let mut s = open_session(&host).await?;
    let result = async {
        match cmd {
            MysqlCmd::Databases => {
                for db in service::mysql::list_databases(&mut s).await? {
                    println!("{db}");
                }
            }
            MysqlCmd::CreateDb { name, charset } => {
                service::mysql::create_database(&mut s, &name, &charset).await?;
                println!("Created database {name}.");
            }
            MysqlCmd::DropDb { name } => {
                service::mysql::drop_database(&mut s, &name).await?;
                println!("Dropped database {name}.");
            }
            MysqlCmd::Users => {
                for (u, h) in service::mysql::list_users(&mut s).await? {
                    println!("{u}@{h}");
                }
            }
            MysqlCmd::CreateUser {
                user,
                host,
                password,
            } => {
                let password = resolve_secret(
                    password,
                    &format!("Password for MySQL user {user}@{host}: "),
                )?;
                service::mysql::create_user(&mut s, &user, &host, &password).await?;
                println!("Created user {user}@{host}.");
            }
            MysqlCmd::Grant { user, host, db } => {
                service::mysql::grant_all(&mut s, &user, &host, &db).await?;
                println!("Granted privileges on {db} to {user}@{host}.");
            }
        }
        Ok(())
    }
    .await;
    s.disconnect().await;
    result
}

/// Open a session, run the block with `s` bound to it, then disconnect.
macro_rules! run_with {
    ($store:expr, $server:expr, |$s:ident| $body:block) => {{
        let __host = resolve($store, $server)?;
        let mut __session = open_session(&__host).await?;
        let $s = &mut __session;
        let __result: anyhow::Result<()> = (async $body).await;
        __session.disconnect().await;
        __result
    }};
}

async fn handle_php(store: &Store, server: &str, cmd: PhpCmd) -> Result<()> {
    run_with!(store, server, |s| {
        match cmd {
            PhpCmd::Versions => {
                for v in service::php::list_versions(s).await? {
                    println!("{v}");
                }
            }
            PhpCmd::Get { version, key, sapi } => {
                println!("{}", service::php::get_ini(s, &version, &sapi, &key).await?);
            }
            PhpCmd::Set {
                version,
                key,
                value,
                sapi,
            } => {
                service::php::set_ini(s, &version, &sapi, &key, &value).await?;
                println!("Set {key} = {value}.");
            }
            PhpCmd::Pools { version } => {
                for p in service::php::list_fpm_pools(s, &version).await? {
                    println!("{p}");
                }
            }
            PhpCmd::Restart { version } => {
                service::php::restart(s, &version).await?;
                println!("Restarted php{version}-fpm.");
            }
        }
        Ok(())
    })
}

async fn handle_postgres(store: &Store, server: &str, cmd: PgCmd) -> Result<()> {
    run_with!(store, server, |s| {
        match cmd {
            PgCmd::Databases => {
                for d in service::postgresql::list_databases(s).await? {
                    println!("{d}");
                }
            }
            PgCmd::Roles => {
                for r in service::postgresql::list_roles(s).await? {
                    println!("{r}");
                }
            }
            PgCmd::CreateDb { name, owner } => {
                service::postgresql::create_database(s, &name, owner.as_deref()).await?;
                println!("Created database {name}.");
            }
            PgCmd::DropDb { name } => {
                service::postgresql::drop_database(s, &name).await?;
                println!("Dropped database {name}.");
            }
            PgCmd::CreateRole { name, password } => {
                let password =
                    resolve_secret(password, &format!("Password for PostgreSQL role {name}: "))?;
                service::postgresql::create_role(s, &name, &password).await?;
                println!("Created role {name}.");
            }
            PgCmd::Grant { db, role } => {
                service::postgresql::grant_all(s, &db, &role).await?;
                println!("Granted {db} to {role}.");
            }
        }
        Ok(())
    })
}

async fn handle_postfix(store: &Store, server: &str, cmd: PostfixCmd) -> Result<()> {
    run_with!(store, server, |s| {
        match cmd {
            PostfixCmd::Domains => {
                for d in service::postfix::list_domains(s).await? {
                    println!("{d}");
                }
            }
            PostfixCmd::AddDomain { domain } => {
                service::postfix::add_domain(s, &domain).await?;
                println!("Added domain {domain}.");
            }
            PostfixCmd::Mailboxes => {
                for m in service::postfix::list_mailboxes(s).await? {
                    println!("{m}");
                }
            }
            PostfixCmd::AddMailbox { email, password } => {
                let password =
                    resolve_secret(password, &format!("Password for mailbox {email}: "))?;
                service::postfix::add_mailbox(s, &email, &password).await?;
                println!("Added mailbox {email}.");
            }
            PostfixCmd::Aliases => {
                for a in service::postfix::list_aliases(s).await? {
                    println!("{a}");
                }
            }
            PostfixCmd::AddAlias { from, to } => {
                service::postfix::add_alias(s, &from, &to).await?;
                println!("Added alias {from} -> {to}.");
            }
            PostfixCmd::Reload => {
                service::postfix::reload(s).await?;
                println!("Reloaded Postfix.");
            }
        }
        Ok(())
    })
}

async fn handle_cron(store: &Store, server: &str, cmd: CronCmd) -> Result<()> {
    run_with!(store, server, |s| {
        match cmd {
            CronCmd::Users => {
                for u in service::crontab::list_users(s).await? {
                    println!("{u}");
                }
            }
            CronCmd::List { user } => {
                for e in service::crontab::list(s, &user).await? {
                    println!("{e}");
                }
            }
            CronCmd::Add {
                user,
                schedule,
                command,
            } => {
                service::crontab::add(s, &user, &schedule, &command.join(" ")).await?;
                println!("Added job for {user}.");
            }
            CronCmd::Remove { user, needle } => {
                let n = service::crontab::remove_matching(s, &user, &needle).await?;
                println!("Removed {n} job(s).");
            }
        }
        Ok(())
    })
}

async fn handle_ftp(store: &Store, server: &str, cmd: FtpCmd) -> Result<()> {
    run_with!(store, server, |s| {
        match cmd {
            FtpCmd::List => {
                for a in service::pureftpd::list_accounts(s).await? {
                    println!("{a}");
                }
            }
            FtpCmd::Add {
                user,
                uid,
                gid,
                home,
                password,
            } => {
                let password =
                    resolve_secret(password, &format!("Password for FTP user {user}: "))?;
                service::pureftpd::add_account(s, &user, uid, gid, &home, &password).await?;
                println!("Added FTP account {user}.");
            }
            FtpCmd::Delete { user } => {
                service::pureftpd::delete_account(s, &user).await?;
                println!("Deleted FTP account {user}.");
            }
            FtpCmd::Passwd { user, password } => {
                let password =
                    resolve_secret(password, &format!("New password for FTP user {user}: "))?;
                service::pureftpd::set_password(s, &user, &password).await?;
                println!("Updated FTP password for {user}.");
            }
        }
        Ok(())
    })
}

async fn handle_mongo(store: &Store, server: &str, cmd: MongoCmd) -> Result<()> {
    run_with!(store, server, |s| {
        match cmd {
            MongoCmd::Databases => {
                for d in service::mongodb::list_databases(s).await? {
                    println!("{d}");
                }
            }
            MongoCmd::Users => {
                for u in service::mongodb::list_users(s).await? {
                    println!("{u}");
                }
            }
            MongoCmd::DropDb { name } => {
                service::mongodb::drop_database(s, &name).await?;
                println!("Dropped database {name}.");
            }
        }
        Ok(())
    })
}

async fn handle_firewall(store: &Store, server: &str, cmd: FirewallCmd) -> Result<()> {
    run_with!(store, server, |s| {
        match cmd {
            FirewallCmd::Allow { ip } => {
                service::firewall::allow(s, &ip).await?;
                println!("Allowed {ip}.");
            }
            FirewallCmd::Deny { ip } => {
                service::firewall::deny(s, &ip).await?;
                println!("Denied {ip}.");
            }
            FirewallCmd::Unallow { ip } => {
                service::firewall::remove_allow(s, &ip).await?;
                println!("Removed allow for {ip}.");
            }
            FirewallCmd::Undeny { ip } => {
                service::firewall::remove_deny(s, &ip).await?;
                println!("Removed deny for {ip}.");
            }
            FirewallCmd::Allowed => {
                for ip in service::firewall::list_allowed(s).await? {
                    println!("{ip}");
                }
            }
            FirewallCmd::Denied => {
                for ip in service::firewall::list_denied(s).await? {
                    println!("{ip}");
                }
            }
            FirewallCmd::Reload => {
                service::firewall::reload(s).await?;
                println!("Reloaded CSF.");
            }
        }
        Ok(())
    })
}

async fn handle_fail2ban(store: &Store, server: &str, cmd: Fail2banCmd) -> Result<()> {
    run_with!(store, server, |s| {
        match cmd {
            Fail2banCmd::Jails => {
                for j in service::fail2ban::list_jails(s).await? {
                    println!("{j}");
                }
            }
            Fail2banCmd::Status { jail } => {
                print!("{}", service::fail2ban::jail_status(s, &jail).await?)
            }
            Fail2banCmd::Ban { jail, ip } => {
                service::fail2ban::ban(s, &jail, &ip).await?;
                println!("Banned {ip} in {jail}.");
            }
            Fail2banCmd::Unban { jail, ip } => {
                service::fail2ban::unban(s, &jail, &ip).await?;
                println!("Unbanned {ip} in {jail}.");
            }
        }
        Ok(())
    })
}

async fn handle_ssl(store: &Store, server: &str, cmd: SslCmd) -> Result<()> {
    run_with!(store, server, |s| {
        match cmd {
            SslCmd::List => {
                for c in service::ssl::list_certificates(s).await? {
                    println!("{:<40} {}", c.name, c.expiry);
                }
            }
            SslCmd::Issue {
                domains,
                email,
                webserver,
            } => {
                service::ssl::issue(s, &domains, &email, &webserver).await?;
                println!("Issued certificate for {}.", domains.join(", "));
            }
            SslCmd::Renew { webserver } => {
                service::ssl::renew(s, &webserver).await?;
                println!("Renewed certificates.");
            }
            SslCmd::Revoke { name } => {
                service::ssl::revoke(s, &name).await?;
                println!("Revoked and deleted {name}.");
            }
        }
        Ok(())
    })
}

async fn handle_docker(store: &Store, server: &str, cmd: DockerCmd) -> Result<()> {
    run_with!(store, server, |s| {
        match cmd {
            DockerCmd::Ps => {
                for c in service::docker::list_containers(s).await? {
                    println!("{:<24} {:<32} {}", c.name, c.image, c.status);
                }
            }
            DockerCmd::Images => {
                for i in service::docker::list_images(s).await? {
                    println!("{i}");
                }
            }
            DockerCmd::Start { name } => {
                service::docker::start(s, &name).await?;
                println!("Started {name}.");
            }
            DockerCmd::Stop { name } => {
                service::docker::stop(s, &name).await?;
                println!("Stopped {name}.");
            }
            DockerCmd::Restart { name } => {
                service::docker::restart(s, &name).await?;
                println!("Restarted {name}.");
            }
            DockerCmd::Remove { name } => {
                service::docker::remove(s, &name).await?;
                println!("Removed {name}.");
            }
        }
        Ok(())
    })
}

async fn handle_backup(store: &Store, server: &str, cmd: BackupCmd) -> Result<()> {
    let host = resolve(store, server)?;
    let mut session = open_session(&host).await?;
    let result: Result<()> = async {
        match cmd {
            BackupCmd::Run { name, paths, dest } => {
                let d = dest.build()?;
                let loc = service::backup::run(&mut session, &name, &paths, &d).await?;
                println!("Backup stored at {loc} ({})", d.describe());
            }
            BackupCmd::Schedule {
                name,
                schedule,
                paths,
                dest,
            } => {
                let d = dest.build()?;
                let script =
                    service::backup::schedule(&mut session, &name, &schedule, &paths, &d).await?;
                println!(
                    "Installed {script} with schedule '{schedule}' -> {}",
                    d.describe()
                );
            }
            BackupCmd::ListLocal { dir } => {
                let files = service::backup::list_local(&mut session, &dir).await?;
                if files.is_empty() {
                    println!("No local backups in {dir}.");
                }
                for file in files {
                    println!("{file}");
                }
            }
            BackupCmd::PruneLocal { dir, keep } => {
                let removed = service::backup::prune_local(&mut session, &dir, keep).await?;
                println!("Removed {removed} old backup(s) from {dir}, keeping {keep}.");
            }
            BackupCmd::RestoreLocal { archive, target } => {
                service::backup::restore_local(&mut session, &archive, &target).await?;
                println!("Restored {archive} into {target}.");
            }
        }
        Ok(())
    }
    .await;
    session.disconnect().await;
    result
}

async fn handle_scripts(store: &Store, base: Option<String>, cmd: ScriptsCmd) -> Result<()> {
    let client = match base {
        Some(base) => ScriptsClient::with_base(base),
        None => ScriptsClient::new(),
    };
    match cmd {
        ScriptsCmd::List => {
            for script in client.list().await? {
                println!(
                    "{:<24} {:<40} up:{} down:{} {}",
                    script.public_id,
                    script.title,
                    script.thumbs_ups,
                    script.thumbs_downs,
                    script.review_status
                );
            }
        }
        ScriptsCmd::Submit {
            title,
            content_file,
            notes,
            sender_email,
            sender_name,
            os_key,
            os_ver,
            ws_name,
        } => {
            let content = match content_file {
                Some(p) => std::fs::read_to_string(&p)?,
                None => std::io::read_to_string(std::io::stdin())?,
            };
            let sub = service::scripts::Submission {
                title: &title,
                content: &content,
                notes: &notes,
                sender_email: &sender_email,
                sender_name: &sender_name,
                os_key: &os_key,
                os_ver: &os_ver,
                ws_name: &ws_name,
            };
            let resp = client.submit(&sub).await?;
            println!("{}", serde_json::to_string_pretty(&resp)?);
        }
        ScriptsCmd::Thumbs { public_id, down } => {
            let resp = client.thumbs(&public_id, !down).await?;
            println!("{}", serde_json::to_string_pretty(&resp)?);
        }
        ScriptsCmd::Downloads { public_id } => {
            client.update_downloads(&public_id).await?;
            println!("Updated download counter for {public_id}.");
        }
        ScriptsCmd::Deploy {
            server,
            public_id,
            path,
            run,
        } => {
            let host = resolve(store, &server)?;
            let mut session = open_session(&host).await?;
            let result: Result<()> = async {
                let catalog = client.list().await?;
                let script = catalog
                    .into_iter()
                    .find(|s| s.public_id == public_id)
                    .context("script not found in catalog")?;
                service::scripts::deploy(&mut session, &script, &path, run).await?;
                println!("Deployed '{}' to {path}.", script.title);
                Ok(())
            }
            .await;
            session.disconnect().await;
            result?;
        }
    }
    Ok(())
}

async fn handle_install(store: &Store, server: &str, cmd: InstallCmd) -> Result<()> {
    run_with!(store, server, |s| {
        match cmd {
            InstallCmd::Phpmyadmin { webserver } => {
                service::installers::install_phpmyadmin(s, &webserver).await?;
                println!("phpMyAdmin installed.");
            }
            InstallCmd::Roundcube { webroot, version } => {
                service::installers::install_roundcube(s, &webroot, &version).await?;
                println!("Roundcube installed to {webroot}.");
            }
            InstallCmd::WpCli => {
                service::installers::install_wp_cli(s).await?;
                println!("WP-CLI installed.");
            }
            InstallCmd::Package { packages } => {
                service::installers::install_packages(s, &packages).await?;
                println!("Installed {}.", packages.join(", "));
            }
            InstallCmd::Service { services } => {
                let known = ServiceId::ALL
                    .iter()
                    .map(|service| service.id())
                    .collect::<Vec<_>>()
                    .join(", ");
                let mut ids = Vec::new();
                for id in services {
                    let service = ServiceId::from_id(&id)
                        .with_context(|| format!("unknown service id '{id}'; known: {known}"))?;
                    ids.push(service);
                }
                let outcomes = service::installers::install_services(s, &ids).await;
                let mut failed = 0usize;
                for outcome in outcomes {
                    if outcome.ok {
                        println!("{}: {}", outcome.id.label(), outcome.message);
                    } else {
                        failed += 1;
                        eprintln!("{}: FAILED — {}", outcome.id.label(), outcome.message);
                    }
                }
                if failed > 0 {
                    bail!("{failed} service installation(s) failed");
                }
            }
        }
        Ok(())
    })
}

async fn handle_varnish(store: &Store, server: &str, cmd: VarnishCmd) -> Result<()> {
    run_with!(store, server, |s| {
        match cmd {
            VarnishCmd::Status => print!("{}", service::varnish::status(s).await?),
            VarnishCmd::Version => println!("{}", service::varnish::version(s).await?),
            VarnishCmd::Backends => print!("{}", service::varnish::backends(s).await?),
            VarnishCmd::Purge => {
                service::varnish::purge_all(s).await?;
                println!("Purged cache.");
            }
            VarnishCmd::Restart => {
                service::varnish::restart(s).await?;
                println!("Restarted Varnish.");
            }
        }
        Ok(())
    })
}

async fn handle_hosts(store: &Store, server: &str, cmd: HostsCmd) -> Result<()> {
    run_with!(store, server, |s| {
        match cmd {
            HostsCmd::List => {
                for h in service::hosts::list(s).await? {
                    println!("{h}");
                }
            }
            HostsCmd::Add { ip, hostname } => {
                service::hosts::add(s, &ip, &hostname).await?;
                println!("Added {hostname} -> {ip}.");
            }
            HostsCmd::Remove { hostname } => {
                service::hosts::remove(s, &hostname).await?;
                println!("Removed entries for {hostname}.");
            }
        }
        Ok(())
    })
}

async fn handle_dns(store: &Store, server: &str, cmd: DnsCmd) -> Result<()> {
    run_with!(store, server, |s| {
        match cmd {
            DnsCmd::List => {
                for ip in service::forwarders::list(s).await? {
                    println!("{ip}");
                }
            }
            DnsCmd::Add { ip } => {
                service::forwarders::add(s, &ip).await?;
                println!("Added nameserver {ip}.");
            }
            DnsCmd::Remove { ip } => {
                service::forwarders::remove(s, &ip).await?;
                println!("Removed nameserver {ip}.");
            }
        }
        Ok(())
    })
}

fn resolve(store: &Store, name_or_key: &str) -> Result<Host> {
    if let Some(h) = store.get_host(name_or_key)? {
        return Ok(h);
    }
    let matches: Vec<Host> = store
        .list_hosts()?
        .into_iter()
        .filter(|h| h.name == name_or_key)
        .collect();
    match matches.len() {
        0 => bail!("no server named '{name_or_key}'"),
        1 => Ok(matches.into_iter().next().expect("one match")),
        _ => bail!(
            "multiple servers are named '{name_or_key}'; use a server key instead: {}",
            matches
                .iter()
                .map(|h| h.key.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn resolve_secret(provided: Option<String>, prompt: &str) -> Result<String> {
    if let Some(secret) = provided {
        return Ok(secret);
    }
    if std::io::stdin().is_terminal() {
        return rpassword::prompt_password(prompt).context("reading password");
    }
    bail!("--password is required when stdin is not a terminal")
}

async fn open_session(host: &Host) -> Result<SshSession> {
    SshSession::connect(host).await.with_context(|| {
        format!(
            "connecting to {}@{}:{}",
            host.username, host.hostname, host.port
        )
    })
}

/// Copy of a host with secrets masked, for terminal output.
fn redact(h: &Host) -> serde_json::Value {
    let mut v = serde_json::to_value(h).unwrap_or(serde_json::json!({}));
    if let Some(obj) = v.as_object_mut() {
        for key in ["password", "private_key", "key_password", "sudo_password"] {
            if let Some(val) = obj.get_mut(key)
                && val.as_str().map(|s| !s.is_empty()).unwrap_or(false)
            {
                *val = serde_json::Value::String("***".into());
            }
        }
        if let Some(settings) = obj.get_mut("settings") {
            *settings = redact_value(settings);
        }
    }
    v
}

fn redact_value(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => serde_json::Value::Object(
            map.iter()
                .map(|(key, value)| {
                    let lower = key.to_ascii_lowercase();
                    let secret = ["pass", "secret", "token", "key", "credential"]
                        .iter()
                        .any(|needle| lower.contains(needle));
                    if secret && value.as_str().map(|s| !s.is_empty()).unwrap_or(false) {
                        (key.clone(), serde_json::Value::String("***".into()))
                    } else {
                        (key.clone(), redact_value(value))
                    }
                })
                .collect(),
        ),
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.iter().map(redact_value).collect())
        }
        other => other.clone(),
    }
}
