use age::secrecy::Secret;
use anyhow::{Context, Result};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

/// Encrypts `input_path` to `output_path` using `age` passphrase encryption.
pub fn encrypt_file(input_path: &Path, output_path: &Path, passphrase: &str) -> Result<()> {
    let mut input = File::open(input_path)
        .with_context(|| format!("Failed to open input file: {}", input_path.display()))?;
    let mut plaintext = Vec::new();
    input.read_to_end(&mut plaintext)?;

    let encryptor = age::Encryptor::with_user_passphrase(Secret::new(passphrase.to_owned()));
    let output = File::create(output_path)
        .with_context(|| format!("Failed to create encrypted file: {}", output_path.display()))?;

    let mut writer = encryptor
        .wrap_output(output)
        .context("Failed to initialize age encryptor")?;
    writer.write_all(&plaintext)?;
    writer.finish()?;

    Ok(())
}

/// Decrypts an `age` passphrase-encrypted file from `input_path` to `output_path`.
pub fn decrypt_file(input_path: &Path, output_path: &Path, passphrase: &str) -> Result<()> {
    let input = File::open(input_path)
        .with_context(|| format!("Failed to open encrypted file: {}", input_path.display()))?;

    let decryptor = match age::Decryptor::new(input)? {
        age::Decryptor::Passphrase(d) => d,
        _ => anyhow::bail!("Expected passphrase-encrypted age file"),
    };

    let mut decrypted = Vec::new();
    let mut reader = decryptor
        .decrypt(&Secret::new(passphrase.to_owned()), None)
        .context("Decryption failed (wrong passphrase?)")?;
    reader.read_to_end(&mut decrypted)?;

    let mut output = File::create(output_path)
        .with_context(|| format!("Failed to create output file: {}", output_path.display()))?;
    output.write_all(&decrypted)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn roundtrip_encryption() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("secret.txt");
        let enc = dir.path().join("secret.txt.age");
        let dec = dir.path().join("secret.dec.txt");

        std::fs::write(&src, b"github-recovery-code-12345").unwrap();
        encrypt_file(&src, &enc, "correct-horse-battery-staple").unwrap();
        decrypt_file(&enc, &dec, "correct-horse-battery-staple").unwrap();

        assert_eq!(std::fs::read(&dec).unwrap(), b"github-recovery-code-12345");
    }
}
