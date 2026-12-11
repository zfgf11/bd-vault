# bd-vault

Incremental encrypted Blu-ray backup CLI with `dvdisaster` RS02 error-correction redundancy.

Licensed under **GPL-3.0-or-later** (compatible with bundling `dvdisaster`).

## Features
- **Zero-install `dvdisaster`**: On macOS (`aarch64`), the `dvdisaster` CLI binary (`0.79.10` NOGUI) is embedded directly into `bd-vault` via `include_bytes!` and extracted automatically at runtime.
- **Multisession (BD-R / BD-R DL)** by default (`--mode multisession`), plus **BD-RE** overwrite mode (`--mode bd-re`).
- **Optional `age` passphrase encryption** (`--encrypt`) + built-in `decrypt` command.
- **`dvdisaster` RS02** error-correction data embedded into every session ISO, plus `verify` command.

## Installation (macOS)
```bash
brew install glib gettext && cargo install --git https://github.com/zfgf11/bd-vault.git
```

## Usage
```bash
# List optical drives
bd-vault devices

# Create an encrypted multisession backup on BD-R / BD-R DL
bd-vault backup --files github-recovery.txt bitwarden-backup.json --encrypt

# Dry-run (build ISO + dvdisaster RS02 ECC without burning)
bd-vault backup --files github-recovery.txt --dry-run --out-dir ./out

# Verify an ISO's dvdisaster ECC integrity
bd-vault verify --iso ./out/bd-vault-20261211-220000.iso

# Decrypt a .tar.age archive
bd-vault decrypt --input vault-20261211-220000.tar.age --output vault.tar
```

## Linux Port Plan
`src/burner.rs` and `src/redundancy.rs` already have `#[cfg(target_os = "linux")]` backends using `xorriso` (`-as mkisofs`, `-devices`, multisession/blanking):
1. Build `dvdisaster` (`./configure --with-gui=no && make`) on Linux `x86_64` / `aarch64` and place the binary at `assets/bin/linux-<arch>/dvdisaster` to embed it via `include_bytes!`.
2. Verify `xorriso` multisession (`-M` / `-dev /dev/sr0`) and `growisofs` fallback on real BD-R / BD-RE hardware.
3. Add Linux packaging (`cargo-deb`, `.spec`) similar to `safeeyes-rs`.
