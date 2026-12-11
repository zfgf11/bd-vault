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
///
/// Priority:
/// 1. Embedded binary compiled into `bd-vault` (extracted to temp cache)
/// 2. Sibling binary next to `bd-vault` (`./dvdisaster` or `./bin/dvdisaster`)
/// 3. System `PATH`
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

/// Creates an ISO-9660/UDF image from `staging_dir` at `iso_path`.
pub fn create_iso(staging_dir: &Path, iso_path: &Path, volume_label: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let status = Command::new("hdiutil")
            .args([
                "makehybrid",
                "-iso",
                "-joliet",
                "-default-volume-name",
                volume_label,
                "-o",
            ])
            .arg(iso_path)
            .arg(staging_dir)
            .status()
            .context("Failed to execute hdiutil makehybrid")?;

        if !status.success() {
            bail!("hdiutil makehybrid failed with status: {status}");
        }
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        let tool = which::which("xorriso")
            .or_else(|_| which::which("genisoimage"))
            .context("Neither xorriso nor genisoimage found on Linux")?;

        let status = Command::new(tool)
            .args(["-as", "mkisofs", "-R", "-J", "-V", volume_label, "-o"])
            .arg(iso_path)
            .arg(staging_dir)
            .status()
            .context("Failed to create ISO image")?;

        if !status.success() {
            bail!("ISO creation failed with status: {status}");
        }
        return Ok(());
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (staging_dir, iso_path, volume_label);
        bail!("ISO creation is only supported on macOS and Linux");
    }
}

/// Augments `iso_path` with dvdisaster RS02 error-correction data.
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
