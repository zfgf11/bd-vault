use anyhow::{bail, Context, Result};
use clap::ValueEnum;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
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

#[derive(Clone, Debug)]
pub struct DiscTrack {
    pub track_number: u32,
    pub session_number: u32,
    pub start_lba: u64,
    pub size_blocks: u64,
}

#[derive(Clone, Debug)]
pub struct DiscSessionsInfo {
    pub disk_device: String,
    pub tracks: Vec<DiscTrack>,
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
    let info = match get_disc_sessions(device) {
        Ok(i) => i,
        Err(_) => return Ok(None),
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

    let mut next_writable: Option<u64> = None;
    let mut cur_nwa: Option<u64> = None;
    let mut cur_blank: Option<bool> = None;

    for line in track_str.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("Track ") && trimmed.ends_with("info:") {
            if cur_blank == Some(true) {
                if let Some(n) = cur_nwa {
                    next_writable = Some(n);
                }
            }
            cur_nwa = None;
            cur_blank = None;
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
    if cur_blank == Some(true) {
        if let Some(n) = cur_nwa {
            next_writable = Some(n);
        }
    }

    let Some(next_writable_address) = next_writable else {
        return Ok(None);
    };
    if info.tracks.is_empty() {
        return Ok(None);
    }

    let recorded_starts: Vec<u64> = info.tracks.iter().map(|t| t.start_lba).collect();
    let last_session_start = if recorded_starts.len() == 1 {
        recorded_starts[0]
    } else {
        pick_latest_valid_session(&info.disk_device, &recorded_starts)
    };

    Ok(Some(MultisessionInfo {
        disk_device: info.disk_device,
        last_session_start,
        next_writable_address,
    }))
}

#[cfg(not(target_os = "macos"))]
pub fn get_multisession_info(_device: Option<&str>) -> Result<Option<MultisessionInfo>> {
    Ok(None)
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

/// Lists all recorded tracks/sessions on the inserted disc (macOS).
#[cfg(target_os = "macos")]
pub fn get_disc_sessions(device: Option<&str>) -> Result<DiscSessionsInfo> {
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
        })
        .context("No optical disc inserted or device name not found")?;

    let mut track_cmd = Command::new("drutil");
    track_cmd.arg("trackinfo");
    if let Some(dev) = device {
        track_cmd.args(["-drive", dev]);
    }
    let track_out = track_cmd
        .output()
        .context("Failed to run drutil trackinfo")?;
    let track_str = String::from_utf8_lossy(&track_out.stdout);

    let mut tracks = Vec::new();
    let mut cur_track: Option<u32> = None;
    let mut cur_session: Option<u32> = None;
    let mut cur_start: Option<u64> = None;
    let mut cur_size: Option<u64> = None;
    let mut cur_blank: Option<bool> = None;

    let flush_track = |t: Option<u32>,
                       s: Option<u32>,
                       start: Option<u64>,
                       size: Option<u64>,
                       blank: Option<bool>,
                       out: &mut Vec<DiscTrack>| {
        if blank == Some(false) {
            if let (Some(track_number), Some(session_number), Some(start_lba), Some(size_blocks)) =
                (t, s, start, size)
            {
                if size_blocks > 0 {
                    out.push(DiscTrack {
                        track_number,
                        session_number,
                        start_lba,
                        size_blocks,
                    });
                }
            }
        }
    };

    for line in track_str.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("Track ") && trimmed.ends_with("info:") {
            flush_track(
                cur_track,
                cur_session,
                cur_start,
                cur_size,
                cur_blank,
                &mut tracks,
            );
            cur_track = None;
            cur_session = None;
            cur_start = None;
            cur_size = None;
            cur_blank = None;
        } else if let Some(val) = trimmed.strip_prefix("trackNumber:") {
            cur_track = val.trim().parse().ok();
        } else if let Some(val) = trimmed.strip_prefix("sessionNumber:") {
            cur_session = val.trim().parse().ok();
        } else if let Some(val) = trimmed.strip_prefix("trackStartAddress:") {
            cur_start = val.trim().split_whitespace().next().and_then(|s| s.parse().ok());
        } else if let Some(val) = trimmed.strip_prefix("trackSize:") {
            cur_size = val.trim().split_whitespace().next().and_then(|s| s.parse().ok());
        } else if let Some(val) = trimmed.strip_prefix("blank:") {
            cur_blank = match val.trim() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            };
        }
    }
    flush_track(
        cur_track,
        cur_session,
        cur_start,
        cur_size,
        cur_blank,
        &mut tracks,
    );

    Ok(DiscSessionsInfo {
        disk_device,
        tracks,
    })
}

#[cfg(not(target_os = "macos"))]
pub fn get_disc_sessions(_device: Option<&str>) -> Result<DiscSessionsInfo> {
    bail!("Disc session reading via drutil is currently macOS-only");
}

#[cfg(target_os = "macos")]
pub fn unmount_disc(disk_device: &str) -> Result<()> {
    let _ = Command::new("diskutil")
        .args(["unmount", disk_device])
        .output();
    Ok(())
}

/// Extracts a recorded track's raw 2048-byte sectors into `out_iso`.
#[cfg(target_os = "macos")]
pub fn extract_track_iso(disk_device: &str, track: &DiscTrack, out_iso: &Path) -> Result<()> {
    unmount_disc(disk_device)?;
    let mut src = File::open(disk_device)
        .with_context(|| format!("Failed to open optical device {disk_device}"))?;
    let mut dst = File::create(out_iso)?;

    let offset = track.start_lba * 2048;
    let total_bytes = track.size_blocks * 2048;
    src.seek(SeekFrom::Start(offset))?;

    let mut remaining = total_bytes;
    let mut buf = vec![0u8; 64 * 1024];
    while remaining > 0 {
        let to_read = (remaining as usize).min(buf.len());
        let n = src.read(&mut buf[..to_read])?;
        if n == 0 {
            break;
        }
        dst.write_all(&buf[..n])?;
        remaining -= n as u64;
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn extract_track_iso(_disk_device: &str, _track: &DiscTrack, _out_iso: &Path) -> Result<()> {
    bail!("Track extraction is currently macOS-only");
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
