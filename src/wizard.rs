use crate::burner::{self, DiscBlankStatus, DiscMode};
use crate::{redundancy, run_backup, run_restore};
use anyhow::{bail, Result};
use console::style;
use dialoguer::{theme::ColorfulTheme, Confirm, Input, Password, Select};
use std::path::PathBuf;

pub fn run() -> Result<()> {
    let theme = ColorfulTheme::default();

    println!(
        "\n{}\n{}\n",
        style("bd-vault — Encrypted Blu-ray Archiver").bold().cyan(),
        style("Use arrow keys (↑/↓) and Enter to navigate.").dim()
    );

    let actions = [
        "Backup files to Blu-ray",
        "Restore / Decrypt an archive",
        "Verify an ISO image (dvdisaster)",
        "List optical drives",
        "Exit",
    ];

    let selection = Select::with_theme(&theme)
        .with_prompt("What would you like to do?")
        .items(&actions)
        .default(0)
        .interact()?;

    match selection {
        0 => backup_wizard(&theme),
        1 => restore_wizard(&theme),
        2 => verify_wizard(&theme),
        3 => burner::list_devices(),
        _ => Ok(()),
    }
}

fn backup_wizard(theme: &ColorfulTheme) -> Result<()> {
    // 1. Collect files / directories
    let mut files: Vec<PathBuf> = Vec::new();
    println!("\n{}", style("Step 1: Select files or directories to back up").bold());

    loop {
        let prompt = if files.is_empty() {
            "Enter file or directory path (drag & drop works too)"
        } else {
            "Add another file/directory path (or leave empty to continue)"
        };

        let raw: String = Input::with_theme(theme)
            .with_prompt(prompt)
            .allow_empty(!files.is_empty())
            .interact_text()?;

        let trimmed = raw.trim().trim_matches('\'').trim_matches('"');
        if trimmed.is_empty() {
            if files.is_empty() {
                continue;
            }
            break;
        }

        let path = PathBuf::from(trimmed);
        if !path.exists() {
            println!("{} Path not found: {}", style("✗").red(), path.display());
            continue;
        }
        println!("{} Added: {}", style("✓").green(), path.display());
        files.push(path);
    }

    // 2. Encryption
    println!("\n{}", style("Step 2: Encryption").bold());
    let encrypt = Confirm::with_theme(theme)
        .with_prompt("Encrypt archive with an age passphrase? (Recommended)")
        .default(true)
        .interact()?;

    let passphrase = if encrypt {
        let pass = Password::with_theme(theme)
            .with_prompt("Enter encryption passphrase")
            .with_confirmation("Confirm passphrase", "Passphrases do not match")
            .interact()?;
        Some(pass)
    } else {
        None
    };

    // 3. Disc mode
    println!("\n{}", style("Step 3: Disc Mode").bold());
    let modes = [
        "Multisession (BD-R / BD-R DL — append new session)",
        "Overwrite (BD-RE — erase and write fresh image)",
    ];
    let mode_idx = Select::with_theme(theme)
        .with_prompt("Select disc type / write mode")
        .items(&modes)
        .default(0)
        .interact()?;
    let mode = if mode_idx == 0 {
        DiscMode::Multisession
    } else {
        DiscMode::BdRe
    };

    // 4. Action: Burn vs Dry-Run
    println!("\n{}", style("Step 4: Output Action").bold());
    let output_choices = [
        "Burn directly to Blu-ray disc",
        "Dry-run (create ISO + dvdisaster ECC locally without burning)",
    ];
    let dry_run = Select::with_theme(theme)
        .with_prompt("Choose target")
        .items(&output_choices)
        .default(0)
        .interact()?
        == 1;

    let out_dir = if dry_run {
        let dir: String = Input::with_theme(theme)
            .with_prompt("Output directory for the ISO image")
            .default("./out".to_string())
            .interact_text()?;
        Some(PathBuf::from(dir.trim()))
    } else {
        None
    };

    // 5. Recovery kit check
    println!("\n{}", style("Step 5: Offline Recovery Kit").bold());
    let blank_status = if dry_run {
        DiscBlankStatus::Unknown
    } else {
        burner::check_disc_blank(None)
    };

    let recovery_prompt = match blank_status {
        DiscBlankStatus::Blank => {
            "New/blank disc detected! Include _RECOVERY/ kit (offline guide + bd-vault binary)?"
        }
        _ => "Include _RECOVERY/ kit (offline guide + bd-vault binary)?",
    };
    let default_recovery = blank_status == DiscBlankStatus::Blank || dry_run;
    let include_recovery = Confirm::with_theme(theme)
        .with_prompt(recovery_prompt)
        .default(default_recovery)
        .interact()?;

    // 6. Summary & Confirmation
    println!("\n{}", style("=== Summary ===").bold().cyan());
    println!("  Files:        {} item(s)", files.len());
    for f in &files {
        println!("                - {}", f.display());
    }
    println!(
        "  Encryption:   {}",
        if encrypt { "age passphrase" } else { "None" }
    );
    println!("  Disc mode:    {mode:?}");
    println!(
        "  Recovery kit: {}",
        if include_recovery { "Included (_RECOVERY/)" } else { "No" }
    );
    println!(
        "  Target:       {}",
        if dry_run {
            format!("Dry-run ({})", out_dir.as_ref().unwrap().display())
        } else {
            "Burn to Blu-ray".to_string()
        }
    );
    println!();

    let proceed = Confirm::with_theme(theme)
        .with_prompt("Proceed?")
        .default(true)
        .interact()?;

    if !proceed {
        bail!("Cancelled by user.");
    }

    run_backup(
        &files,
        encrypt,
        passphrase,
        mode,
        None,
        dry_run,
        out_dir.as_deref(),
        include_recovery,
        !include_recovery,
    )
}

fn restore_wizard(theme: &ColorfulTheme) -> Result<()> {
    let raw: String = Input::with_theme(theme)
        .with_prompt("Path to .tar or .tar.age archive")
        .interact_text()?;
    let input = PathBuf::from(raw.trim().trim_matches('\'').trim_matches('"'));

    let out_raw: String = Input::with_theme(theme)
        .with_prompt("Destination directory")
        .default("./restored".to_string())
        .interact_text()?;
    let out_dir = PathBuf::from(out_raw.trim());

    run_restore(&input, &out_dir)
}

fn verify_wizard(theme: &ColorfulTheme) -> Result<()> {
    let raw: String = Input::with_theme(theme)
        .with_prompt("Path to ISO image to verify")
        .interact_text()?;
    let iso = PathBuf::from(raw.trim().trim_matches('\'').trim_matches('"'));

    redundancy::verify_iso(&iso)
}
