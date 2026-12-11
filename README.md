# bd-vault

**Incremental, encrypted Blu-ray archiving with built-in `dvdisaster` error-correction redundancy.**

`bd-vault` lets you back up sensitive files (such as account recovery codes and encrypted Bitwarden exports) onto **BD-R / BD-R DL** discs session by session—without wasting a full disc for a few kilobytes—while protecting every session with `age` encryption and `dvdisaster` RS02 forward error correction.

---

## Features

- **Incremental Multisession (BD-R / BD-R DL)** by default, plus **BD-RE** overwrite support (`--mode bd-re`)
- **Zero-Install `dvdisaster`:** On Apple Silicon macOS (`aarch64`), `dvdisaster 0.79.10` (CLI) is embedded directly into the binary
- **Optional `age` Passphrase Encryption:** Standard, auditable `.tar.age` archives—recoverable even without `bd-vault`
- **Automatic Blank-Disc Recovery Kit:** Detects new/blank discs and offers to include a `_RECOVERY/` folder with offline instructions and the `bd-vault` binary
- **Built-in Verification & Restore:** `verify` checks `dvdisaster` RS02 integrity; `restore` decrypts and extracts in one command

---

## Installation (macOS)

```bash
brew install glib gettext xorriso && git clone --depth 1 https://github.com/zfgf11/bd-vault.git /tmp/bd-vault && cargo install --path /tmp/bd-vault && rm -rf /tmp/bd-vault
```

> **macOS BD-R Multisession Note:** macOS's optical driver (`drutil` / `IOBDMedia`) and `cdrtools` (`cdrecord` 3.02a09) have OS/driver limitations with incremental BD-R multisession. On macOS, **single-session BD-R** and **BD-RE** (`--mode bd-re`) work reliably; full incremental BD-R multisession is targeted for the Linux port (`xorriso`).

---

## Usage

### Guided Mode (Recommended)
Simply run `bd-vault` with no arguments to launch the interactive step-by-step wizard (like `archinstall`):

```bash
bd-vault
```

### CLI Subcommands (for scripting)

#### 1. List optical drives
```bash
bd-vault devices
```

### 2. Back up files to Blu-ray
```bash
# Encrypted multisession backup (recommended for BD-R / BD-R DL)
bd-vault backup --files github-recovery.txt bitwarden-backup.json --encrypt

# Dry-run: build ISO + dvdisaster RS02 ECC locally without burning
bd-vault backup --files github-recovery.txt --encrypt --dry-run --out-dir ./out

# Always include or skip the _RECOVERY/ kit
bd-vault backup --files github-recovery.txt --with-recovery
bd-vault backup --files github-recovery.txt --no-recovery
```

### 3. Verify & Restore
```bash
# Verify dvdisaster RS02 ECC integrity of an ISO
bd-vault verify --iso ./out/bd-vault-20261211-220000.iso

# Decrypt and extract a .tar.age archive in one step
bd-vault restore --input /Volumes/BDVAULT/vault-20261211-220000.tar.age --out-dir ./restored

# Decrypt only
bd-vault decrypt --input /Volumes/BDVAULT/vault-20261211-220000.tar.age --output vault.tar
```

---

## Recovering Without `bd-vault`

Every session is stored as a standard ISO filesystem containing standard `.tar` or `.tar.age` archives. You are never locked into `bd-vault`:

```bash
age -d -o vault.tar vault-20261211-220000.tar.age
tar -xf vault.tar
```

If a disc develops read errors over time, you can repair the ISO using `dvdisaster -f -i disc.iso`.

---

## License

Licensed under **GPL-3.0-or-later** (see [LICENSE](LICENSE)) due to bundling `dvdisaster`.
