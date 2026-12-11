use anyhow::Result;
use std::fs;
use std::path::Path;

const RECOVERY_README: &str = r#"bd-vault Recovery Guide / Wiederherstellungs-Anleitung
========================================================

Diese Disc enthält gesicherte Dateien im Standardformat:
- Unverschlüsselt: vault-<zeitstempel>.tar
- Verschlüsselt:   vault-<zeitstempel>.tar.age (Standard age-Format mit Passphrase)
- Fehlerkorrektur: Jedes Session-ISO enthält dvdisaster RS02 ECC-Daten.

1. Schnelle Wiederherstellung mit dem beiliegenden bd-vault Binary (Offline):
---------------------------------------------------------------------------
Falls für dein System ein Binary unter `_RECOVERY/bin/<os>-<arch>/bd-vault` liegt:

  # Entschlüsseln + Entpacken in einem Schritt:
  ./bd-vault restore --input /pfad/zur/disc/vault-YYYYMMDD-HHMMSS.tar.age --out-dir ./restored

  # Nur Entschlüsseln:
  ./bd-vault decrypt --input /pfad/zur/disc/vault-YYYYMMDD-HHMMSS.tar.age --output vault.tar

2. Wiederherstellung ohne bd-vault (Standard-Tools auf macOS / Linux / Windows):
--------------------------------------------------------------------------------
Du bist NICHT von bd-vault abhängig! Nutze einfach das offizielle `age`-CLI (https://age-encryption.org):

  # 1. Archiv entschlüsseln (fragt nach deiner Passphrase):
  age -d -o vault.tar vault-YYYYMMDD-HHMMSS.tar.age

  # 2. Archiv entpacken:
  tar -xf vault.tar

  (Falls unverschlüsselt gesichert wurde, direkt `tar -xf vault-YYYYMMDD-HHMMSS.tar` ausführen.)

3. Bei Lesefehlern / Kratzern auf der Disc (dvdisaster):
--------------------------------------------------------
Jede Session wurde mit `dvdisaster` (Methode RS02) geschützt.
Falls Dateien nicht mehr lesbar sind:
  1. Image von der Disc einlesen (z. B. mit `dvdisaster -r -i disc.iso` oder `ddrescue`)
  2. Fehlerhafte Sektoren reparieren:
     dvdisaster -f -i disc.iso
  3. Repariertes ISO mounten und wie oben beschrieben entpacken.
"#;

/// Populates `<staging_dir>/_RECOVERY/` with offline recovery instructions
/// and available `bd-vault` binaries (current executable + optional `assets/recovery-bin/`).
pub fn add_recovery_kit(staging_dir: &Path, include_binary: bool) -> Result<()> {
    let recovery_dir = staging_dir.join("_RECOVERY");
    fs::create_dir_all(&recovery_dir)?;
    fs::write(recovery_dir.join("README_RECOVERY.txt"), RECOVERY_README)?;

    if include_binary {
        if let Ok(exe_path) = std::env::current_exe() {
            let os_arch = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
            let bin_dir = recovery_dir.join("bin").join(os_arch);
            fs::create_dir_all(&bin_dir)?;
            if let Some(name) = exe_path.file_name() {
                let _ = fs::copy(&exe_path, bin_dir.join(name));
            }
        }

        // Also copy any prebuilt cross-platform binaries if present in assets/recovery-bin/
        let extra_dir = Path::new("assets").join("recovery-bin");
        if extra_dir.is_dir() {
            copy_dir_recursive(&extra_dir, &recovery_dir.join("bin"))?;
        }
    }

    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let target = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}
