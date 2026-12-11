mod burner;
mod crypto;
mod recovery;
mod redundancy;
mod wizard;

use anyhow::{Context, Result};
use burner::{DiscBlankStatus, DiscMode};
use chrono::Utc;
use clap::{Parser, Subcommand};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use tempfile::tempdir;

#[derive(Parser)]
#[command(name = "bd-vault")]
#[command(about = "Incremental encrypted Blu-ray backup CLI with dvdisaster redundancy")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Package, optionally encrypt, add dvdisaster redundancy, and burn files to Blu-ray
    Backup {
        /// One or more files or directories to include in this backup session
        #[arg(short, long, required = true, num_args = 1..)]
        files: Vec<PathBuf>,

        /// Encrypt the archive with an age passphrase
        #[arg(short, long)]
        encrypt: bool,

        /// Disc mode: multisession (for BD-R / BD-R DL) or bd-re (for rewritable discs)
        #[arg(short, long, value_enum, default_value_t = DiscMode::Multisession)]
        mode: DiscMode,

        /// Optical drive identifier (optional)
        #[arg(short, long)]
        device: Option<String>,

        /// Create the ISO + dvdisaster ECC without burning to disc
        #[arg(long)]
        dry_run: bool,

        /// Optional directory to save the generated ISO image
        #[arg(short, long)]
        out_dir: Option<PathBuf>,

        /// Always include the _RECOVERY/ folder (guide + binary)
        #[arg(long, conflicts_with = "no_recovery")]
        with_recovery: bool,

        /// Skip the _RECOVERY/ folder even on a blank disc
        #[arg(long)]
        no_recovery: bool,
    },
    /// Verify an ISO image using embedded dvdisaster
    Verify {
        /// Path to the ISO image to verify
        #[arg(short, long)]
        iso: PathBuf,
    },
    /// Decrypt an age-encrypted archive (.tar.age)
    Decrypt {
        /// Path to the .age file
        #[arg(short, long)]
        input: PathBuf,

        /// Output path for the decrypted file
        #[arg(short, long)]
        output: PathBuf,
    },
    /// Decrypt (if .age) and extract a backup archive (.tar or .tar.age) into a directory
    Restore {
        /// Path to the .tar or .tar.age archive
        #[arg(short, long)]
        input: PathBuf,

        /// Destination directory to extract files into
        #[arg(short, long, default_value = "./restored")]
        out_dir: PathBuf,
    },
    /// List available optical drives
    Devices,
    /// List all sessions and files on the inserted Blu-ray disc
    Sessions {
        /// Optical drive identifier (optional)
        #[arg(short, long)]
        device: Option<String>,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        None => wizard::run(),
        Some(Commands::Devices) => burner::list_devices(),
        Some(Commands::Sessions { device }) => list_sessions_cli(device.as_deref()),
        Some(Commands::Verify { iso }) => redundancy::verify_iso(&iso),
        Some(Commands::Decrypt { input, output }) => {
            let pass = rpassword::prompt_password("Enter decryption passphrase: ")?;
            crypto::decrypt_file(&input, &output, &pass)
        }
        Some(Commands::Restore { input, out_dir }) => run_restore(&input, &out_dir),
        Some(Commands::Backup {
            files,
            encrypt,
            mode,
            device,
            dry_run,
            out_dir,
            with_recovery,
            no_recovery,
        }) => run_backup(
            &files,
            encrypt,
            None,
            mode,
            device.as_deref(),
            dry_run,
            out_dir.as_deref(),
            with_recovery,
            no_recovery,
        ),
    }
}

fn prompt_yes_no(question: &str, default_yes: bool) -> Result<bool> {
    print!("{question}");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    let trimmed = answer.trim().to_lowercase();
    if trimmed.is_empty() {
        return Ok(default_yes);
    }
    Ok(matches!(trimmed.as_str(), "y" | "yes" | "j" | "ja"))
}

pub fn run_restore(input: &Path, out_dir: &Path) -> Result<()> {
    fs::create_dir_all(out_dir)?;
    let is_age = input
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("age"));

    let work_dir = tempdir()?;
    let tar_path = if is_age {
        let pass = rpassword::prompt_password("Enter decryption passphrase: ")?;
        let decrypted_tar = work_dir.path().join("decrypted.tar");
        crypto::decrypt_file(input, &decrypted_tar, &pass)?;
        decrypted_tar
    } else {
        input.to_path_buf()
    };

    let tar_file = File::open(&tar_path)
        .with_context(|| format!("Failed to open archive: {}", tar_path.display()))?;
    let mut archive = tar::Archive::new(tar_file);
    archive.unpack(out_dir)?;
    println!("Restored files to {}", out_dir.display());
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn run_backup(
    files: &[PathBuf],
    encrypt: bool,
    passphrase: Option<String>,
    mode: DiscMode,
    device: Option<&str>,
    dry_run: bool,
    out_dir: Option<&Path>,
    with_recovery: bool,
    no_recovery: bool,
) -> Result<()> {
    let work_dir = tempdir()?;
    let staging_dir = work_dir.path().join("staging");
    fs::create_dir_all(&staging_dir)?;

    let include_recovery = if with_recovery {
        true
    } else if no_recovery || dry_run {
        false
    } else if burner::check_disc_blank(device) == DiscBlankStatus::Blank {
        prompt_yes_no(
            "New/blank disc detected! Include _RECOVERY/ kit (offline guide + bd-vault binary)? [Y/n]: ",
            true,
        )?
    } else {
        false
    };

    if include_recovery {
        recovery::add_recovery_kit(&staging_dir, true)?;
        println!("Added _RECOVERY/ kit to this session.");
    }

    let timestamp = Utc::now().format("%Y%m%d-%H%M%S").to_string();
    let tar_path = work_dir.path().join(format!("vault-{timestamp}.tar"));

    {
        let tar_file = File::create(&tar_path)?;
        let mut tar_builder = tar::Builder::new(tar_file);
        for path in files {
            let name = path
                .file_name()
                .context("Input path must have a file name")?;
            if path.is_dir() {
                tar_builder.append_dir_all(name, path)?;
            } else {
                tar_builder.append_path_with_name(path, name)?;
            }
        }
        tar_builder.finish()?;
    }

    let archive_in_staging = if encrypt {
        let pass = match passphrase {
            Some(p) => p,
            None => {
                let p = rpassword::prompt_password("Enter encryption passphrase: ")?;
                let confirm = rpassword::prompt_password("Confirm passphrase: ")?;
                if p != confirm {
                    anyhow::bail!("Passphrases do not match");
                }
                p
            }
        };
        let enc_path = staging_dir.join(format!("vault-{timestamp}.tar.age"));
        crypto::encrypt_file(&tar_path, &enc_path, &pass)?;
        enc_path
    } else {
        let dest = staging_dir.join(format!("vault-{timestamp}.tar"));
        fs::copy(&tar_path, &dest)?;
        dest
    };

    if mode == DiscMode::Multisession {
        let ecc_name = format!(
            "{}.ecc",
            archive_in_staging
                .file_name()
                .context("Missing archive file name")?
                .to_string_lossy()
        );
        let ecc_path = staging_dir.join(ecc_name);
        redundancy::add_file_ecc(&archive_in_staging, &ecc_path)?;
    }

    let iso_name = format!("bd-vault-{timestamp}.iso");
    let iso_path = match out_dir {
        Some(dir) => {
            fs::create_dir_all(dir)?;
            dir.join(&iso_name)
        }
        None => work_dir.path().join(&iso_name),
    };

    let multisession = if !dry_run && mode == DiscMode::Multisession {
        burner::get_multisession_info(device)?
    } else {
        None
    };

    let volume_label = "BDVAULT";
    redundancy::create_iso(&staging_dir, &iso_path, volume_label, multisession.as_ref())?;

    if mode == DiscMode::BdRe {
        redundancy::add_dvdisaster_ecc(&iso_path)?;
    }

    if dry_run {
        println!("Dry run complete. ISO with dvdisaster ECC: {}", iso_path.display());
        return Ok(());
    }

    burner::burn_iso(&iso_path, mode, device)?;
    println!("Backup burned successfully ({mode:?}).");
    Ok(())
}

pub fn list_sessions_cli(device: Option<&str>) -> Result<()> {
    let info = burner::get_disc_sessions(device)?;
    if info.tracks.is_empty() {
        println!("No recorded sessions found on {}.", info.disk_device);
        return Ok(());
    }
    let tmp = tempdir()?;
    println!("Disc: {} ({} track(s))", info.disk_device, info.tracks.len());
    for track in &info.tracks {
        let iso = tmp.path().join(format!("track-{}.iso", track.track_number));
        burner::extract_track_iso(&info.disk_device, track, &iso)?;
        match redundancy::list_iso_files(&iso) {
            Ok(files) => {
                println!(
                    "  Session {} (Track {}, LBA {}, {} blocks): {}",
                    track.session_number,
                    track.track_number,
                    track.start_lba,
                    track.size_blocks,
                    files.join(", ")
                );
            }
            Err(_) => {
                println!(
                    "  Session {} (Track {}, LBA {}, {} blocks): [incomplete / unreadable]",
                    track.session_number, track.track_number, track.start_lba, track.size_blocks
                );
            }
        }
    }
    Ok(())
}
