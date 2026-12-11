# AGENTS.md

Developer & agent guide for `bd-vault`.

## Architecture

- `src/main.rs`: CLI (`clap`) with `backup`, `verify`, `decrypt`, `restore`, and `devices` subcommands.
- `src/crypto.rs`: `age` passphrase encryption/decryption (`encrypt_file`, `decrypt_file`) and unit tests.
- `src/redundancy.rs`: ISO creation (`hdiutil` on macOS, `xorriso`/`genisoimage` on Linux) and `dvdisaster` RS02 augmentation (`-mRS02 -c -i`) + verification (`-t -i`).
  - Embeds `assets/bin/macos-aarch64/dvdisaster` via `include_bytes!` on `macos-aarch64` and extracts it to `temp_dir()/bd-vault-bin/dvdisaster` on demand.
- `src/burner.rs`: Cross-platform optical drive abstraction (`drutil` on macOS, `xorriso` on Linux), including `check_disc_blank` for blank-disc detection.
- `src/recovery.rs`: Generates `_RECOVERY/README_RECOVERY.txt` and copies the current executable (plus any cross-platform binaries in `assets/recovery-bin/`) into `_RECOVERY/bin/`.

## Building & Testing

```bash
# Run unit tests
cargo test

# End-to-end dry-run + dvdisaster verification
mkdir -p /tmp/bdv-test && echo "test" > /tmp/bdv-test/codes.txt
cargo run -- backup --files /tmp/bdv-test/codes.txt --with-recovery --dry-run --out-dir /tmp/bdv-test/out
cargo run -- verify --iso /tmp/bdv-test/out/*.iso
rm -rf /tmp/bdv-test
```

## Rebuilding Embedded `dvdisaster` (macOS arm64)

```bash
git clone --depth 1 https://github.com/speed47/dvdisaster.git /tmp/dvdisaster-src
cd /tmp/dvdisaster-src
./configure --with-gui=no
make -j8
cp dvdisaster /path/to/bd-vault/assets/bin/macos-aarch64/dvdisaster
```

## Linux Port Plan

`src/burner.rs` and `src/redundancy.rs` already contain `#[cfg(target_os = "linux")]` implementations using `xorriso`:
1. Build `dvdisaster` (`./configure --with-gui=no && make`) on Linux `x86_64` / `aarch64` and place it at `assets/bin/linux-<arch>/dvdisaster`, then wire `include_bytes!` in `src/redundancy.rs`.
2. Test `xorriso` multisession burning (`-dev /dev/sr0`) and `BD-RE` blanking (`-blank as_needed`) on real Linux hardware; add a `growisofs` fallback if needed.
3. Add Linux packaging (`cargo-deb`, `.spec`) and CI release workflows.
