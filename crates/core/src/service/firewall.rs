//! Firewall management across CSF, UFW, and firewalld.

use crate::error::{Error, Result};
use crate::exec::sh_quote;
use crate::service::{ensure_not_own_address, is_ip, is_ip_or_cidr};
use crate::ssh::SshSession;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Csf,
    Ufw,
    Firewalld,
}

impl Backend {
    pub fn label(self) -> &'static str {
        match self {
            Backend::Csf => "CSF",
            Backend::Ufw => "UFW",
            Backend::Firewalld => "firewalld",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    pub proto: String,
    pub state: String,
    pub recv_q: u64,
    pub send_q: u64,
    pub local_addr: String,
    pub local_port: String,
    pub peer_addr: String,
    pub peer_port: String,
    pub process: String,
    pub pid: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InterfaceTraffic {
    pub name: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub rx_packets: u64,
    pub tx_packets: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrafficSnapshot {
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub rx_packets: u64,
    pub tx_packets: u64,
    pub interfaces: Vec<InterfaceTraffic>,
}

#[derive(Debug, Clone)]
pub struct FirewallSnapshot {
    pub backend: Option<Backend>,
    pub allowed: Vec<String>,
    pub denied: Vec<String>,
    pub connections: Vec<Connection>,
    pub traffic: TrafficSnapshot,
}

pub async fn backend(session: &mut SshSession) -> Result<Backend> {
    let out = session
        .sudo(
            "if command -v csf >/dev/null 2>&1; then echo csf; \
             elif command -v ufw >/dev/null 2>&1; then echo ufw; \
             elif command -v firewall-cmd >/dev/null 2>&1; then echo firewalld; \
             else echo none; fi",
        )
        .await?;
    match out.stdout.trim() {
        "csf" => Ok(Backend::Csf),
        "ufw" => Ok(Backend::Ufw),
        "firewalld" => Ok(Backend::Firewalld),
        _ => Err(Error::NotFound(
            "supported firewall (csf, ufw, firewalld)".into(),
        )),
    }
}

fn check(ip: &str) -> Result<()> {
    if !is_ip_or_cidr(ip) {
        return Err(Error::Invalid(format!("invalid address: {ip}")));
    }
    Ok(())
}

fn rich_rule(ip: &str, action: &str) -> String {
    let family = if ip.contains(':') { "ipv6" } else { "ipv4" };
    format!("rule family=\"{family}\" source address=\"{ip}\" {action}")
}

async fn csf(session: &mut SshSession, args: &str) -> Result<()> {
    SshSession::expect_ok(session.sudo(&format!("csf {args}")).await?, "csf").map(|_| ())
}

async fn firewalld_rule(session: &mut SshSession, rule: &str, add: bool) -> Result<()> {
    let flag = if add {
        "--add-rich-rule"
    } else {
        "--remove-rich-rule"
    };
    let cmd = format!(
        "firewall-cmd --permanent {flag}={rule} && firewall-cmd --reload",
        flag = flag,
        rule = sh_quote(rule)
    );
    SshSession::expect_ok(session.sudo(&cmd).await?, "firewalld rule")?;
    Ok(())
}

pub async fn allow(session: &mut SshSession, ip: &str) -> Result<()> {
    check(ip)?;
    match backend(session).await? {
        Backend::Csf => csf(session, &format!("-a {}", sh_quote(ip))).await,
        Backend::Ufw => SshSession::expect_ok(
            session
                .sudo(&format!("ufw allow from {}", sh_quote(ip)))
                .await?,
            "ufw allow",
        )
        .map(|_| ()),
        Backend::Firewalld => firewalld_rule(session, &rich_rule(ip, "accept"), true).await,
    }
}

pub async fn deny(session: &mut SshSession, ip: &str) -> Result<()> {
    check(ip)?;
    ensure_not_own_address(session, ip).await?;
    match backend(session).await? {
        Backend::Csf => csf(session, &format!("-d {}", sh_quote(ip))).await,
        // UFW applies the first matching rule, so an appended deny would be
        // shadowed by any earlier `allow 22/80/443`. Insert it at the top;
        // `insert 1` fails on an empty ruleset, so fall back to appending.
        Backend::Ufw => SshSession::expect_ok(
            session
                .sudo(&format!(
                    "ufw insert 1 deny from {ip} 2>/dev/null || ufw deny from {ip}",
                    ip = sh_quote(ip)
                ))
                .await?,
            "ufw deny",
        )
        .map(|_| ()),
        Backend::Firewalld => firewalld_rule(session, &rich_rule(ip, "drop"), true).await,
    }
}

pub async fn remove_allow(session: &mut SshSession, ip: &str) -> Result<()> {
    check(ip)?;
    match backend(session).await? {
        Backend::Csf => csf(session, &format!("-ar {}", sh_quote(ip))).await,
        Backend::Ufw => SshSession::expect_ok(
            session
                .sudo(&format!("ufw delete allow from {}", sh_quote(ip)))
                .await?,
            "ufw delete allow",
        )
        .map(|_| ()),
        Backend::Firewalld => firewalld_rule(session, &rich_rule(ip, "accept"), false).await,
    }
}

pub async fn remove_deny(session: &mut SshSession, ip: &str) -> Result<()> {
    check(ip)?;
    match backend(session).await? {
        Backend::Csf => csf(session, &format!("-dr {}", sh_quote(ip))).await,
        Backend::Ufw => SshSession::expect_ok(
            session
                .sudo(&format!("ufw delete deny from {}", sh_quote(ip)))
                .await?,
            "ufw delete deny",
        )
        .map(|_| ()),
        Backend::Firewalld => firewalld_rule(session, &rich_rule(ip, "drop"), false).await,
    }
}

/// Parse `ss -H -tunap` output into structured connections.
pub fn parse_connections(stdout: &str) -> Vec<Connection> {
    let mut connections = Vec::new();
    for line in stdout.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 6 {
            continue;
        }
        let proto = parts[0].to_string();
        let state = parts[1].to_string();
        if !matches!(
            proto.as_str(),
            "tcp" | "udp" | "raw" | "u_str" | "u_dgr" | "u_seq"
        ) {
            continue;
        }
        let recv_q = parts[2].parse::<u64>().unwrap_or(0);
        let send_q = parts[3].parse::<u64>().unwrap_or(0);
        let (local_addr, local_port) = split_endpoint(parts[4]);
        let (peer_addr, peer_port) = split_endpoint(parts[5]);
        if local_port.is_empty() && peer_port.is_empty() {
            continue;
        }
        let rest = parts[6..].join(" ");
        let (process, pid) = parse_process(&rest);
        connections.push(Connection {
            proto,
            state,
            recv_q,
            send_q,
            local_addr,
            local_port,
            peer_addr,
            peer_port,
            process,
            pid,
        });
    }
    connections.sort_by(|a, b| {
        a.peer_addr
            .cmp(&b.peer_addr)
            .then_with(|| a.peer_port.cmp(&b.peer_port))
            .then_with(|| a.local_port.cmp(&b.local_port))
    });
    connections
}

fn split_endpoint(endpoint: &str) -> (String, String) {
    let endpoint = endpoint.trim();
    if let Some(rest) = endpoint.strip_prefix('[')
        && let Some((addr, port)) = rest.split_once("]:")
    {
        return (addr.to_string(), port.to_string());
    }
    match endpoint.rsplit_once(':') {
        Some((addr, port)) => (addr.trim_matches(['[', ']']).to_string(), port.to_string()),
        None => (endpoint.to_string(), String::new()),
    }
}

fn parse_process(rest: &str) -> (String, String) {
    let Some(start) = rest.find("users:((") else {
        return (String::new(), String::new());
    };
    let tail = &rest[start + 8..];
    let process = tail.split('"').nth(1).unwrap_or("").to_string();
    let pid = rest
        .split("pid=")
        .nth(1)
        .and_then(|value| value.split([',', ')']).next())
        .unwrap_or("")
        .to_string();
    (process, pid)
}

pub async fn connections(session: &mut SshSession) -> Result<Vec<Connection>> {
    let out = session
        .sudo("ss -H -tunap 2>/dev/null || ss -H -tanp 2>/dev/null")
        .await?;
    if !out.ok() {
        return Err(Error::Command {
            exit_code: out.exit_code,
            stderr: format!("ss: {}", out.detail()),
        });
    }
    Ok(parse_connections(&out.stdout))
}

pub async fn traffic(session: &mut SshSession) -> Result<TrafficSnapshot> {
    let out = session.sudo("cat /proc/net/dev").await?;
    if !out.ok() {
        return Err(Error::Command {
            exit_code: out.exit_code,
            stderr: format!("/proc/net/dev: {}", out.detail()),
        });
    }
    Ok(parse_traffic(&out.stdout))
}

pub fn parse_traffic(stdout: &str) -> TrafficSnapshot {
    let mut snapshot = TrafficSnapshot::default();
    for line in stdout.lines() {
        let Some((name, values)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() || name == "lo" {
            continue;
        }
        let fields: Vec<&str> = values.split_whitespace().collect();
        if fields.len() < 10 {
            continue;
        }
        let rx_bytes = fields[0].parse::<u64>().unwrap_or(0);
        let rx_packets = fields[1].parse::<u64>().unwrap_or(0);
        let tx_bytes = fields[8].parse::<u64>().unwrap_or(0);
        let tx_packets = fields[9].parse::<u64>().unwrap_or(0);
        snapshot.rx_bytes = snapshot.rx_bytes.saturating_add(rx_bytes);
        snapshot.tx_bytes = snapshot.tx_bytes.saturating_add(tx_bytes);
        snapshot.rx_packets = snapshot.rx_packets.saturating_add(rx_packets);
        snapshot.tx_packets = snapshot.tx_packets.saturating_add(tx_packets);
        snapshot.interfaces.push(InterfaceTraffic {
            name: name.to_string(),
            rx_bytes,
            tx_bytes,
            rx_packets,
            tx_packets,
        });
    }
    snapshot.interfaces.sort_by(|a, b| a.name.cmp(&b.name));
    snapshot
}

/// Collect firewall backend, rules, live sockets, and interface traffic in a
/// single SSH round trip. Propagates SSH/sudo failures so a pooled poller
/// invalidates and reconnects after a dropped session.
pub async fn snapshot(session: &mut SshSession) -> Result<FirewallSnapshot> {
    const SEP: &str = "---REMOTEPANEL-FW-SEP---";
    let cmd = format!(
        r#"b=none
if command -v csf >/dev/null 2>&1; then b=csf
elif command -v ufw >/dev/null 2>&1; then b=ufw
elif command -v firewall-cmd >/dev/null 2>&1; then b=firewalld
fi
printf '%s\n' "$b"
printf '%s\n' {sep}
ss -H -tunap 2>/dev/null || ss -H -tanp 2>/dev/null || true
printf '%s\n' {sep}
cat /proc/net/dev 2>/dev/null || true
printf '%s\n' {sep}
case "$b" in
  csf) cat /etc/csf/csf.allow 2>/dev/null || true ;;
  ufw) ufw status 2>/dev/null || true ;;
  firewalld) firewall-cmd --permanent --list-rich-rules 2>/dev/null || true ;;
esac
printf '%s\n' {sep}
if [ "$b" = csf ]; then cat /etc/csf/csf.deny 2>/dev/null || true; fi"#,
        sep = sh_quote(SEP),
    );
    let out = session.sudo(&cmd).await?;
    if !out.ok() {
        return Err(Error::Command {
            exit_code: out.exit_code,
            stderr: format!("firewall snapshot: {}", out.detail()),
        });
    }
    let mut sections = out.stdout.split(SEP);
    let backend_str = sections.next().unwrap_or("").trim();
    let ss_out = sections.next().unwrap_or("");
    let traffic_out = sections.next().unwrap_or("");
    let rules_a = sections.next().unwrap_or("");
    let rules_b = sections.next().unwrap_or("");

    let backend = match backend_str {
        "csf" => Some(Backend::Csf),
        "ufw" => Some(Backend::Ufw),
        "firewalld" => Some(Backend::Firewalld),
        _ => None,
    };
    let connections = parse_connections(ss_out);
    let traffic = parse_traffic(traffic_out);
    let (allowed, denied) = match backend {
        Some(Backend::Csf) => (parse_csf_lines(rules_a), parse_csf_lines(rules_b)),
        Some(Backend::Ufw) => (
            parse_filtered_lines(rules_a, "ALLOW"),
            parse_filtered_lines(rules_a, "DENY"),
        ),
        Some(Backend::Firewalld) => (
            parse_filtered_lines(rules_a, "accept"),
            parse_filtered_lines(rules_a, "drop"),
        ),
        None => (Vec::new(), Vec::new()),
    };
    Ok(FirewallSnapshot {
        backend,
        allowed,
        denied,
        connections,
        traffic,
    })
}

fn parse_csf_lines(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_string)
        .collect()
}

fn parse_filtered_lines(stdout: &str, needle: &str) -> Vec<String> {
    stdout
        .lines()
        .map(str::trim)
        .filter(|line| line.contains(needle))
        .map(str::to_string)
        .collect()
}

/// Add a deny rule and terminate any sockets currently connected to the IP.
pub async fn block_live(session: &mut SshSession, ip: &str) -> Result<String> {
    if !is_ip(ip) {
        return Err(Error::Invalid(format!("invalid address: {ip}")));
    }
    deny(session, ip).await?;
    let _ = session
        .sudo(&format!("ss -K dst {} 2>/dev/null || true", sh_quote(ip)))
        .await;
    let _ = session
        .sudo(&format!(
            "conntrack -D -d {} 2>/dev/null || true",
            sh_quote(ip)
        ))
        .await;
    Ok(format!("Blocked {ip} and terminated its active sockets"))
}

pub async fn reload(session: &mut SshSession) -> Result<()> {
    match backend(session).await? {
        Backend::Csf => csf(session, "-r").await,
        Backend::Ufw => {
            SshSession::expect_ok(session.sudo("ufw reload").await?, "ufw reload").map(|_| ())
        }
        Backend::Firewalld => SshSession::expect_ok(
            session.sudo("firewall-cmd --reload").await?,
            "firewalld reload",
        )
        .map(|_| ()),
    }
}

async fn read_csf(session: &mut SshSession, path: &str) -> Result<Vec<String>> {
    let out = session.sudo(&format!("cat {}", sh_quote(path))).await?;
    SshSession::expect_ok(out, "read csf list").map(|out| {
        out.stdout
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(str::to_string)
            .collect()
    })
}

async fn read_ufw(session: &mut SshSession, action: &str) -> Result<Vec<String>> {
    let out = session.sudo("ufw status").await?;
    SshSession::expect_ok(out, "ufw status").map(|out| {
        out.stdout
            .lines()
            .map(str::trim)
            .filter(|line| line.contains(action))
            .map(str::to_string)
            .collect()
    })
}

async fn read_firewalld(session: &mut SshSession, action: &str) -> Result<Vec<String>> {
    let out = session
        .sudo("firewall-cmd --permanent --list-rich-rules")
        .await?;
    SshSession::expect_ok(out, "firewalld rules").map(|out| {
        out.stdout
            .lines()
            .map(str::trim)
            .filter(|line| line.contains(action))
            .map(str::to_string)
            .collect()
    })
}

pub async fn list_allowed(session: &mut SshSession) -> Result<Vec<String>> {
    match backend(session).await? {
        Backend::Csf => read_csf(session, "/etc/csf/csf.allow").await,
        Backend::Ufw => read_ufw(session, "ALLOW").await,
        Backend::Firewalld => read_firewalld(session, "accept").await,
    }
}

pub async fn list_denied(session: &mut SshSession) -> Result<Vec<String>> {
    match backend(session).await? {
        Backend::Csf => read_csf(session, "/etc/csf/csf.deny").await,
        Backend::Ufw => read_ufw(session, "DENY").await,
        Backend::Firewalld => read_firewalld(session, "drop").await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ss_connections() {
        let output = "tcp ESTAB 0 0 192.168.1.140:22 192.168.1.50:52144 users:((\"sshd\",pid=1234,fd=3))\nudp UNCONN 0 0 0.0.0.0:68 0.0.0.0:* users:((\"dhclient\",pid=88,fd=6))\n";
        let connections = parse_connections(output);
        assert_eq!(connections.len(), 2);
        let sshd = connections
            .iter()
            .find(|connection| connection.process == "sshd")
            .expect("sshd connection");
        assert_eq!(sshd.peer_addr, "192.168.1.50");
        assert_eq!(sshd.peer_port, "52144");
        assert_eq!(sshd.pid, "1234");
        assert_eq!(sshd.recv_q, 0);
        assert_eq!(sshd.send_q, 0);
    }

    #[test]
    fn parses_interface_traffic() {
        let output = "Inter-|   Receive                                                |  Transmit\n face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n  eth0: 1000 10 0 0 0 0 0 0 2000 20 0 0 0 0 0 0\n    lo: 50 1 0 0 0 0 0 0 50 1 0 0 0 0 0 0\n";
        let traffic = parse_traffic(output);
        assert_eq!(traffic.rx_bytes, 1000);
        assert_eq!(traffic.tx_bytes, 2000);
        assert_eq!(traffic.rx_packets, 10);
        assert_eq!(traffic.interfaces.len(), 1);
    }

    #[test]
    fn rich_rules_use_the_right_family() {
        assert!(rich_rule("192.0.2.1", "accept").contains("family=\"ipv4\""));
        assert!(rich_rule("2001:db8::1", "drop").contains("family=\"ipv6\""));
        assert!(rich_rule("192.0.2.0/24", "accept").contains("192.0.2.0/24"));
    }
}
