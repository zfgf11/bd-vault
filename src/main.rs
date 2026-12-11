mod burner;
mod crypto;
mod redundancy;

use anyhow::{Context, Result};
use burner::DiscMode;
use chrono::Utc;
use clap::{Parser, Subcommand};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use tempfile::tempdir;

#[derive(Parser)]
#[command(name = "bd-vault")]
#[command(about = "Incremental encrypted Blu-ray backup CLI with dvdisaster redundancy")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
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
    /// List available optical drives
    Devices,
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Devices => burner::list_devices(),
        Commands::Verify { iso } => redundancy::verify_iso(&iso),
        Commands::Decrypt { input, output } => {
            let pass = rpassword::prompt_password("Enter decryption passphrase: ")?;
            crypto::decrypt_file(&input, &output, &pass)
        }
        Commands::Backup {
            files,
            encrypt,
            mode,
            device,
            dry_run,
            out_dir,
        } => run_backup(&files, encrypt, mode, device.as_deref(), dry_run, out_dir.as_deref()),
    }
}

fn run_backup(
    files: &[PathBuf],
    encrypt: bool,
    mode: DiscMode,
    device: Option<&str>,
    dry_run: bool,
    out_dir: Option<&Path>,
) -> Result<()> {
    let work_dir = tempdir()?;
    let staging_dir = work_dir.path().join("staging");
    fs::create_dir_all(&staging_dir)?;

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

    if encrypt {
        let pass = rpassword::prompt_password("Enter encryption passphrase: ")?;
        let confirm = rpassword::prompt_password("Confirm passphrase: ")?;
        if pass != confirm {
            anyhow::bail!("Passphrases do not match");
        }
        let enc_path = staging_dir.join(format!("vault-{timestamp}.tar.age"));
        crypto::encrypt_file(&tar_path, &enc_path, &pass)?;
    } else {
        let dest = staging_dir.join(format!("vault-{timestamp}.tar"));
        fs::copy(&tar_path, dest)?;
    }

    let iso_name = format!("bd-vault-{timestamp}.iso");
    let iso_path = match out_dir {
        Some(dir) => {
            fs::create_dir_all(dir)?;
            dir.join(&iso_name)
        }
        None => work_dir.path().join(&iso_name),
    };

    let volume_label = format!("BDVAULT_{timestamp}");
    redundancy::create_iso(&staging_dir, &iso_path, &volume_label)?;
    redundancy::add_dvdisaster_ecc(&iso_path)?;

    if dry_run {
        println!("Dry run complete. ISO with dvdisaster ECC: {}", iso_path.display());
        return Ok(());
    }

    burner::burn_iso(&iso_path, mode, device)?;
    println!("Backup burned successfully ({mode:?}).");
    Ok(())
}
