//! System information and OS detection (the original panel's `Linux` / `SystemSettings`).

use crate::error::Result;
use crate::model::OperatingSystem;
use crate::ssh::SshSession;

/// Detect the remote operating system, mirroring the original panel's `operating_system_*`
/// host attributes derived from `/etc/os-release` and `uname`.
pub async fn detect_os(session: &mut SshSession) -> Result<OperatingSystem> {
    let out = session
        .exec("cat /etc/os-release 2>/dev/null; echo '---'; uname -m; echo '---'; uname -s")
        .await?;
    let mut os_release = String::new();
    let mut arch = String::new();
    let mut kernel = String::new();
    for (i, block) in out.stdout.split("---").enumerate() {
        match i {
            0 => os_release = block.to_string(),
            1 => arch = block.trim().to_string(),
            _ => kernel = block.trim().to_string(),
        }
    }

    let mut id = String::new();
    let mut version_id = String::new();
    let mut pretty = String::new();
    for line in os_release.lines() {
        if let Some((k, v)) = line.split_once('=') {
            let v = v.trim().trim_matches('"').to_string();
            match k.trim() {
                "ID" => id = v,
                "VERSION_ID" => version_id = v,
                "PRETTY_NAME" => pretty = v,
                _ => {}
            }
        }
    }

    let is_32bit = arch.contains("i386")
        || arch.contains("i686")
        || arch.contains("armv7")
        || arch.contains("armhf");

    Ok(OperatingSystem {
        id: id.clone(),
        release_id: id.clone(),
        release_version_id: version_id.clone(),
        os_class: kernel,
        release_pretty_name: pretty.clone(),
        is_32bit,
        name: if pretty.is_empty() { id } else { pretty },
        arch,
    })
}

/// A compact system snapshot for the dashboard.
#[derive(Debug, Clone, Default)]
pub struct SystemInfo {
    pub hostname: String,
    pub uptime: String,
    pub kernel: String,
    pub memory: String,
    pub disk: String,
    pub os: String,
    pub ip: String,
    pub cores: String,
    pub load: String,
    pub disk_free: String,
    pub memory_percent: u8,
    pub disk_percent: u8,
    pub cpu_percent: u8,
}

/// List pending package updates (the original panel's `SystemUpdatesManager`).
pub async fn list_updates(session: &mut SshSession) -> Result<Vec<String>> {
    let out = session
        .exec(
            "if command -v apt-get >/dev/null 2>&1; then apt-get -s upgrade 2>/dev/null | grep '^Inst'; \
             elif command -v dnf >/dev/null 2>&1; then dnf -q check-update 2>/dev/null; \
             elif command -v yum >/dev/null 2>&1; then yum -q check-update 2>/dev/null; fi",
        )
        .await?;
    Ok(out
        .stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect())
}

/// Apply all pending updates.
pub async fn upgrade(session: &mut SshSession) -> Result<String> {
    let cmd = "if command -v apt-get >/dev/null 2>&1; then \
                 DEBIAN_FRONTEND=noninteractive apt-get -y update && apt-get -y upgrade; \
               elif command -v dnf >/dev/null 2>&1; then dnf -y upgrade; \
               elif command -v yum >/dev/null 2>&1; then yum -y update; \
               else echo 'no supported package manager' >&2; exit 1; fi";
    SshSession::expect_ok(
        session
            .sudo_timeout(cmd, std::time::Duration::from_secs(20 * 60))
            .await?,
        "system upgrade",
    )
    .map(|o| o.stdout)
}

/// Whether a reboot is pending.
pub async fn reboot_required(session: &mut SshSession) -> Result<bool> {
    let out = session
        .exec(
            "if [ -f /var/run/reboot-required ]; then echo yes; \
             elif command -v needs-restarting >/dev/null 2>&1; then \
               if needs-restarting -r >/dev/null 2>&1; then echo no; else echo yes; fi; \
             else echo no; fi",
        )
        .await?;
    Ok(out.stdout.trim() == "yes")
}

/// Request a reboot. `--no-block` returns immediately; if the SSH connection
/// closes while the command is being issued, that is treated as success.
pub async fn reboot(session: &mut SshSession) -> Result<String> {
    power(session, "reboot").await
}

/// Request a power-off. The machine will remain offline until started again.
pub async fn shutdown(session: &mut SshSession) -> Result<String> {
    power(session, "poweroff").await
}

async fn power(session: &mut SshSession, action: &str) -> Result<String> {
    let cmd = format!(
        "if command -v systemctl >/dev/null 2>&1; then systemctl {action} --no-block; \
         elif command -v shutdown >/dev/null 2>&1; then \
           if [ {action} = reboot ]; then shutdown -r now; else shutdown -h now; fi; \
         elif [ {action} = reboot ]; then reboot; \
         else poweroff; fi"
    );
    match session.sudo(&cmd).await {
        Ok(out) if out.ok() => Ok(format!(
            "{} requested; the server will go offline",
            if action == "reboot" {
                "Reboot"
            } else {
                "Shutdown"
            }
        )),
        Ok(out) => Err(crate::Error::Command {
            exit_code: out.exit_code,
            stderr: format!("{action}: {}", out.detail()),
        }),
        Err(crate::Error::Ssh(_)) => Ok(format!(
            "{} requested; the SSH connection closed",
            if action == "reboot" {
                "Reboot"
            } else {
                "Shutdown"
            }
        )),
        Err(err) => Err(err),
    }
}

/// Cancel a pending shutdown/reboot when the system supports `shutdown -c`.
pub async fn cancel_shutdown(session: &mut SshSession) -> Result<String> {
    let out = session
        .sudo("if command -v shutdown >/dev/null 2>&1; then shutdown -c; else echo 'shutdown not available' >&2; exit 1; fi")
        .await?;
    SshSession::expect_ok(out, "cancel shutdown")
        .map(|_| "Scheduled reboot/shutdown cancelled".into())
}

pub async fn info(session: &mut SshSession) -> Result<SystemInfo> {
    let out = session
        .exec(
            r#"export LC_ALL=C
echo "hostname=$(hostname 2>/dev/null)"
echo "uptime=$(uptime -p 2>/dev/null || uptime 2>/dev/null)"
echo "kernel=$(uname -r 2>/dev/null)"
echo "os=$(. /etc/os-release 2>/dev/null; printf '%s' "$PRETTY_NAME")"
echo "ip=$(hostname -I 2>/dev/null | awk '{print $1}')"
echo "cores=$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null)"
echo "load=$(cut -d' ' -f1-3 /proc/loadavg 2>/dev/null)"
echo "mem=$(free -h 2>/dev/null | awk '/^Mem:/{print $3" / "$2}')"
echo "mem_pct=$(free 2>/dev/null | awk '/^Mem:/{if($2>0) printf "%.0f", $3/$2*100; else print 0}')"
echo "disk=$(df -h / 2>/dev/null | awk 'NR==2{print $3" / "$2}')"
echo "disk_pct=$(df -P / 2>/dev/null | awk 'NR==2{gsub("%","",$5); print $5}')"
echo "disk_free=$(df -h / 2>/dev/null | awk 'NR==2{print $4}')"
read -r _ u1 n1 s1 i1 w1 q1 sq1 st1 _ < /proc/stat 2>/dev/null
t1=$((u1 + n1 + s1 + i1 + w1 + q1 + sq1 + st1)); idle1=$((i1 + w1))
sleep 0.5 2>/dev/null || sleep 1
read -r _ u2 n2 s2 i2 w2 q2 sq2 st2 _ < /proc/stat 2>/dev/null
t2=$((u2 + n2 + s2 + i2 + w2 + q2 + sq2 + st2)); idle2=$((i2 + w2))
dt=$((t2 - t1)); di=$((idle2 - idle1))
if [ "$dt" -gt 0 ]; then echo "cpu_pct=$((100 * (dt - di) / dt))"; else echo "cpu_pct=0"; fi
"#,
        )
        .await?;

    let mut info = SystemInfo::default();
    for line in out.stdout.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim().to_string();
        match key.trim() {
            "hostname" => info.hostname = value,
            "uptime" => info.uptime = value,
            "kernel" => info.kernel = value,
            "os" => info.os = value,
            "ip" => info.ip = value,
            "cores" => info.cores = value,
            "load" => info.load = value,
            "mem" => info.memory = value,
            "mem_pct" => info.memory_percent = percent(&value),
            "disk" => info.disk = value,
            "disk_pct" => info.disk_percent = percent(&value),
            "disk_free" => info.disk_free = value,
            "cpu_pct" => info.cpu_percent = percent(&value),
            _ => {}
        }
    }
    Ok(info)
}

fn percent(value: &str) -> u8 {
    value
        .trim()
        .trim_end_matches('%')
        .parse::<f32>()
        .ok()
        .map(|value| value.clamp(0.0, 100.0) as u8)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::percent;

    #[test]
    fn percent_values_are_clamped() {
        assert_eq!(percent("46"), 46);
        assert_eq!(percent("46%"), 46);
        assert_eq!(percent("not-a-number"), 0);
        assert_eq!(percent("120"), 100);
    }
}
