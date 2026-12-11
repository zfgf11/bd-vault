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

/// Creates a standalone ISO-9660/Joliet/RockRidge image from `staging_dir` at `iso_path`,
/// padded to >= 4 MiB and 64 KiB Blu-ray ECC cluster alignment.
pub fn create_iso(staging_dir: &Path, iso_path: &Path, volume_label: &str) -> Result<()> {
    if let Ok(xorriso) = which::which("xorriso") {
        let status = Command::new(xorriso)
            .args(["-as", "mkisofs", "-R", "-J", "-V", volume_label, "-o"])
            .arg(iso_path)
            .arg(staging_dir)
            .status()
            .context("Failed to create ISO image with xorriso")?;

        if !status.success() {
            bail!("xorriso ISO creation failed with status: {status}");
        }
        pad_iso_for_bluray(iso_path)?;
        return Ok(());
    }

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
        pad_iso_for_bluray(iso_path)?;
        return Ok(());
    }

    #[cfg(not(target_os = "macos"))]
    {
        bail!("xorriso is required to create ISO images on this platform");
    }
}

/// Lists files inside a standalone ISO using `xorriso`.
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

/// Pads an ISO image to at least 4 MiB (2048 sectors) and a multiple of
/// 64 KiB (32 sectors = 1 Blu-ray ECC cluster) so BD-R drives don't fail on tiny tracks.
fn pad_iso_for_bluray(iso_path: &Path) -> Result<()> {
    let min_bytes: u64 = 4 * 1024 * 1024;
    let cluster_bytes: u64 = 64 * 1024;
    let file = fs::OpenOptions::new().write(true).open(iso_path)?;
    let len = file.metadata()?.len();
    let target = len.max(min_bytes);
    let rem = target % cluster_bytes;
    let padded = if rem == 0 {
        target
    } else {
        target + (cluster_bytes - rem)
    };
    if padded > len {
        file.set_len(padded)?;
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
