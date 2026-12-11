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
                if text.contains("no media") || text.contains("none") && !text.contains("bd-r") {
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

        let status = cmd.status().context("Failed to run drutil burn")?;
        if !status.success() {
            bail!("drutil burn failed with status: {status}");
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
