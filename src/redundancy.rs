use crate::burner::MultisessionInfo;
use anyhow::{bail, Context, Result};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const EMBEDDED_DVDISASTER: Option<&[u8]> =
    Some(include_bytes!("../assets/bin/macos-aarch64/dvdisaster"));

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
const EMBEDDED_DVDISASTER: Option<&[u8]> = None;

/// Locates or extracts the bundled `dvdisaster` binary.
pub fn find_dvdisaster() -> Result<PathBuf> {
    if let Some(bytes) = EMBEDDED_DVDISASTER {
        let cache_dir = std::env::temp_dir().join("bd-vault-bin");
        fs::create_dir_all(&cache_dir)?;
        let bin_path = cache_dir.join("dvdisaster");

        let needs_write = match fs::metadata(&bin_path) {
            Ok(meta) => meta.len() != bytes.len() as u64,
            Err(_) => true,
        };

        if needs_write {
            fs::write(&bin_path, bytes)
                .with_context(|| format!("Failed to extract dvdisaster to {}", bin_path.display()))?;
            fs::set_permissions(&bin_path, fs::Permissions::from_mode(0o755))?;
        }
        return Ok(bin_path);
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let bundled = dir.join("dvdisaster");
            if bundled.is_file() {
                return Ok(bundled);
            }
            let bin_bundled = dir.join("bin").join("dvdisaster");
            if bin_bundled.is_file() {
                return Ok(bin_bundled);
            }
        }
    }

    which::which("dvdisaster").context(
        "dvdisaster binary not found (not embedded for this target and not in PATH).",
    )
}

/// Creates an ISO-9660/Joliet/RockRidge image from `staging_dir` at `iso_path`.
/// When `multisession` is `Some`, uses `xorriso -as mkisofs -C ... -M ...` so
/// all previous sessions' files remain visible in Finder alongside the new session.
pub fn create_iso(
    staging_dir: &Path,
    iso_path: &Path,
    volume_label: &str,
    multisession: Option<&MultisessionInfo>,
) -> Result<()> {
    let xorriso = which::which("xorriso")
        .context("xorriso is required (install via `brew install xorriso`)")?;

    if let Some(ms) = multisession {
        #[cfg(target_os = "macos")]
        crate::burner::unmount_disc(&ms.disk_device)?;

        let c_arg = format!("{},{}", ms.last_session_start, ms.next_writable_address);
        let m_arg = format!("stdio:{}", ms.disk_device);

        let status = Command::new(xorriso)
            .args([
                "-as",
                "mkisofs",
                "-C",
                &c_arg,
                "-M",
                &m_arg,
                "-R",
                "-J",
                "-V",
                volume_label,
                "-o",
            ])
            .arg(iso_path)
            .arg(staging_dir)
            .status()
            .context("Failed to run xorriso multisession ISO builder")?;

        if !status.success() {
            bail!("xorriso multisession ISO creation failed with status: {status}");
        }
        return Ok(());
    }

    let status = Command::new(xorriso)
        .args(["-as", "mkisofs", "-R", "-J", "-V", volume_label, "-o"])
        .arg(iso_path)
        .arg(staging_dir)
        .status()
        .context("Failed to create ISO image with xorriso")?;

    if !status.success() {
        bail!("xorriso ISO creation failed with status: {status}");
    }
    Ok(())
}

/// Lists files inside an ISO using `xorriso`.
pub fn list_iso_files(iso_path: &Path) -> Result<Vec<String>> {
    let xorriso = which::which("xorriso").context("xorriso is required to inspect ISO images")?;
    let out = Command::new(xorriso)
        .args(["-indev"])
        .arg(iso_path)
        .args(["-ls", "/"])
        .output()
        .context("Failed to inspect ISO with xorriso")?;

    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if !out.status.success() || combined.contains("No ISO 9660 image") {
        bail!("Not a valid ISO 9660 session");
    }

    let files = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let trimmed = l.trim().trim_matches('\'');
            if trimmed.is_empty() || trimmed.starts_with("xorriso") {
                None
            } else {
                Some(trimmed.to_string())
            }
        })
        .collect();
    Ok(files)
}

/// Extracts all files from `iso_path` into `dest_dir` using `xorriso`.
pub fn extract_iso(iso_path: &Path, dest_dir: &Path) -> Result<()> {
    let xorriso = which::which("xorriso").context("xorriso is required to extract ISO images")?;
    fs::create_dir_all(dest_dir)?;
    let status = Command::new(xorriso)
        .args(["-osirrox", "on", "-indev"])
        .arg(iso_path)
        .args(["-extract", "/"])
        .arg(dest_dir)
        .status()
        .context("Failed to extract ISO with xorriso")?;

    if !status.success() {
        bail!("xorriso ISO extraction failed with status: {status}");
    }
    Ok(())
}

/// Creates a separate `dvdisaster` RS01 `.ecc` file for an individual archive.
pub fn add_file_ecc(archive_path: &Path, ecc_path: &Path) -> Result<()> {
    let dvdisaster = find_dvdisaster()?;
    let status = Command::new(&dvdisaster)
        .args(["-mRS01", "-c", "-i"])
        .arg(archive_path)
        .arg("-e")
        .arg(ecc_path)
        .status()
        .with_context(|| format!("Failed to run {}", dvdisaster.display()))?;

    if !status.success() {
        bail!("dvdisaster RS01 ECC generation failed with status: {status}");
    }
    Ok(())
}

/// Augments a standalone ISO image with dvdisaster RS02 error-correction data (for BD-RE).
pub fn add_dvdisaster_ecc(iso_path: &Path) -> Result<()> {
    let dvdisaster = find_dvdisaster()?;
    let status = Command::new(&dvdisaster)
        .args(["-mRS02", "-c", "-i"])
        .arg(iso_path)
        .status()
        .with_context(|| format!("Failed to run {}", dvdisaster.display()))?;

    if !status.success() {
        bail!("dvdisaster failed with status: {status}");
    }
    Ok(())
}

/// Verifies an ISO image's dvdisaster error-correction data (`dvdisaster -t -i <iso>`).
pub fn verify_iso(iso_path: &Path) -> Result<()> {
    let dvdisaster = find_dvdisaster()?;
    let status = Command::new(&dvdisaster)
        .args(["-t", "-i"])
        .arg(iso_path)
        .status()
        .with_context(|| format!("Failed to run {}", dvdisaster.display()))?;

    if !status.success() {
        bail!("dvdisaster verification failed with status: {status}");
    }
    Ok(())
}
