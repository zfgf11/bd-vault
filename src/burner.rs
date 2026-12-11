use anyhow::{bail, Context, Result};
use clap::ValueEnum;
use std::path::Path;
use std::process::Command;

#[derive(Copy, Clone, Debug, Eq, PartialEq, ValueEnum)]
pub enum DiscMode {
    /// Append a new session to a BD-R / BD-R DL disc.
    Multisession,
    /// Overwrite a rewritable BD-RE disc with a fresh image.
    BdRe,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum DiscBlankStatus {
    Blank,
    NotBlank,
    Unknown,
}

#[derive(Clone, Debug)]
pub struct MultisessionInfo {
    pub disk_device: String,
    pub last_session_start: u64,
    pub next_writable_address: u64,
}

/// Checks whether the inserted disc appears to be blank/new.
pub fn check_disc_blank(device: Option<&str>) -> DiscBlankStatus {
    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("drutil");
        cmd.arg("status");
        if let Some(dev) = device {
            cmd.args(["-drive", dev]);
        }
        if let Ok(out) = cmd.output() {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout).to_lowercase();
                if text.contains("no media") || (text.contains("none") && !text.contains("bd-r")) {
                    return DiscBlankStatus::Unknown;
                }
                if text.contains("blank") || text.contains("sessions: 0") {
                    return DiscBlankStatus::Blank;
                }
                if text.contains("sessions:") {
                    return DiscBlankStatus::NotBlank;
                }
            }
        }
        DiscBlankStatus::Unknown
    }

    #[cfg(target_os = "linux")]
    {
        let dev = device.unwrap_or("/dev/sr0");
        if let Ok(out) = Command::new("xorriso").args(["-dev", dev, "-toc"]).output() {
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )
            .to_lowercase();
            if text.contains("is blank") || text.contains("blank medium") {
                return DiscBlankStatus::Blank;
            }
            if text.contains("toc layout") || text.contains("session") {
                return DiscBlankStatus::NotBlank;
            }
        }
        DiscBlankStatus::Unknown
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = device;
        DiscBlankStatus::Unknown
    }
}

/// Queries multisession track offsets on an existing appendable disc (macOS).
#[cfg(target_os = "macos")]
pub fn get_multisession_info(device: Option<&str>) -> Result<Option<MultisessionInfo>> {
    let mut status_cmd = Command::new("drutil");
    status_cmd.arg("status");
    if let Some(dev) = device {
        status_cmd.args(["-drive", dev]);
    }
    let status_out = status_cmd.output().context("Failed to run drutil status")?;
    let status_str = String::from_utf8_lossy(&status_out.stdout);

    let disk_device = status_str
        .lines()
        .find_map(|line| {
            let idx = line.find("Name:")?;
            let val = line[idx + 5..].trim();
            if val.starts_with("/dev/disk") {
                Some(val.to_string())
            } else {
                None
            }
        });

    let Some(disk_device) = disk_device else {
        return Ok(None);
    };

    let mut track_cmd = Command::new("drutil");
    track_cmd.arg("trackinfo");
    if let Some(dev) = device {
        track_cmd.args(["-drive", dev]);
    }
    let track_out = track_cmd
        .output()
        .context("Failed to run drutil trackinfo")?;
    let track_str = String::from_utf8_lossy(&track_out.stdout);

    let mut recorded_starts: Vec<u64> = Vec::new();
    let mut next_writable: Option<u64> = None;

    let mut cur_start: Option<u64> = None;
    let mut cur_nwa: Option<u64> = None;
    let mut cur_blank: Option<bool> = None;

    let flush_track = |start: Option<u64>,
                       nwa: Option<u64>,
                       blank: Option<bool>,
                       rec_starts: &mut Vec<u64>,
                       next_w: &mut Option<u64>| {
        match blank {
            Some(false) => {
                if let Some(s) = start {
                    rec_starts.push(s);
                }
            }
            Some(true) => {
                if let Some(n) = nwa {
                    *next_w = Some(n);
                }
            }
            None => {}
        }
    };

    for line in track_str.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("Track ") && trimmed.ends_with("info:") {
            flush_track(
                cur_start,
                cur_nwa,
                cur_blank,
                &mut recorded_starts,
                &mut next_writable,
            );
            cur_start = None;
            cur_nwa = None;
            cur_blank = None;
        } else if let Some(val) = trimmed.strip_prefix("trackStartAddress:") {
            cur_start = val.trim().split_whitespace().next().and_then(|s| s.parse().ok());
        } else if let Some(val) = trimmed.strip_prefix("nextWritableAddress:") {
            if val.contains("(valid)") {
                cur_nwa = val.trim().split_whitespace().next().and_then(|s| s.parse().ok());
            }
        } else if let Some(val) = trimmed.strip_prefix("blank:") {
            cur_blank = match val.trim() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            };
        }
    }
    flush_track(
        cur_start,
        cur_nwa,
        cur_blank,
        &mut recorded_starts,
        &mut next_writable,
    );

    let Some(next_writable_address) = next_writable else {
        return Ok(None);
    };
    if recorded_starts.is_empty() {
        return Ok(None);
    }

    let last_session_start = if recorded_starts.len() == 1 {
        recorded_starts[0]
    } else {
        pick_latest_valid_session(&disk_device, &recorded_starts)
    };

    Ok(Some(MultisessionInfo {
        disk_device,
        last_session_start,
        next_writable_address,
    }))
}

#[cfg(target_os = "macos")]
fn pick_latest_valid_session(disk_device: &str, recorded_starts: &[u64]) -> u64 {
    let Ok(xorriso) = which::which("xorriso") else {
        return *recorded_starts.last().unwrap();
    };
    let _ = unmount_disc(disk_device);
    let indev = format!("stdio:{disk_device}");

    for &start in recorded_starts.iter().rev() {
        if let Ok(out) = Command::new(&xorriso)
            .args([
                "-indev",
                &indev,
                "-load",
                "sbsector",
                &start.to_string(),
                "-ls",
                "/",
            ])
            .output()
        {
            let combined = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            if out.status.success() && !combined.contains("No ISO 9660 image") {
                return start;
            }
        }
    }

    *recorded_starts.last().unwrap()
}

#[cfg(not(target_os = "macos"))]
pub fn get_multisession_info(_device: Option<&str>) -> Result<Option<MultisessionInfo>> {
    Ok(None)
}

#[cfg(target_os = "macos")]
pub fn unmount_disc(disk_device: &str) -> Result<()> {
    let status = Command::new("diskutil")
        .args(["unmount", disk_device])
        .status()
        .context("Failed to run diskutil unmount")?;
    if !status.success() {
        // Ignore if already unmounted, only warn
        eprintln!("Note: diskutil unmount {disk_device} exited with {status}");
    }
    Ok(())
}

pub fn list_devices() -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let status = Command::new("drutil")
            .arg("list")
            .status()
            .context("Failed to run drutil list")?;
        if !status.success() {
            bail!("drutil list failed with status: {status}");
        }
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        let status = Command::new("xorriso")
            .arg("-devices")
            .status()
            .context("Failed to run xorriso -devices")?;
        if !status.success() {
            bail!("xorriso -devices failed with status: {status}");
        }
        return Ok(());
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        bail!("Device listing is only supported on macOS and Linux");
    }
}

pub fn burn_iso(iso_path: &Path, mode: DiscMode, device: Option<&str>) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("drutil");
        cmd.arg("burn");
        if mode == DiscMode::Multisession {
            cmd.arg("-appendable");
        } else {
            cmd.arg("-erase");
        }
        if let Some(dev) = device {
            cmd.args(["-drive", dev]);
        }
        cmd.arg(iso_path);
        cmd.stdout(std::process::Stdio::piped());
        cmd.stderr(std::process::Stdio::piped());

        let mut child = cmd.spawn().context("Failed to run drutil burn")?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let err_handle = std::thread::spawn(move || {
            let mut failed = false;
            if let Some(err) = stderr {
                use std::io::{BufRead, BufReader};
                for line in BufReader::new(err).lines().map_while(Result::ok) {
                    eprintln!("{line}");
                    if line.contains("Burn failed:") {
                        failed = true;
                    }
                }
            }
            failed
        });

        let mut out_failed = false;
        if let Some(out) = stdout {
            use std::io::{BufRead, BufReader};
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                println!("{line}");
                if line.contains("Burn failed:") {
                    out_failed = true;
                }
            }
        }

        let err_failed = err_handle.join().unwrap_or(false);
        let status = child.wait().context("Failed to wait for drutil burn")?;
        if !status.success() || out_failed || err_failed {
            bail!("drutil burn failed (status: {status})");
        }
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        let dev = device.unwrap_or("/dev/sr0");
        let mut cmd = Command::new("xorriso");
        cmd.args(["-dev", dev]);
        if mode == DiscMode::BdRe {
            cmd.args(["-blank", "as_needed"]);
        }
        cmd.args(["-write_type", "auto", "-isosize", "-add_plainly", "none"]);
        cmd.arg(iso_path);

        let status = cmd.status().context("Failed to run xorriso")?;
        if !status.success() {
            bail!("xorriso burn failed with status: {status}");
        }
        return Ok(());
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (iso_path, mode, device);
        bail!("Burning is only supported on macOS and Linux");
    }
}
