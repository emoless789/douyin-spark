//! Admin credentials from the `admin:` block of `backend/config.yml`.
//!
//! On first start (username/password empty or a placeholder) random
//! credentials are generated and written back into that block as plain text,
//! as the operator asked. Only the `admin:` block is touched, line by line, so
//! the rest of the file and its comments are preserved.

use crate::middleware::auth::hash_password;
use anyhow::{Context, Result, bail};
use rand::Rng;
use serde_yaml_ng::Value;
use std::path::{Path, PathBuf};

/// Values that mean "not configured yet" and trigger generation.
const PLACEHOLDERS: &[&str] = &["", "change-me", "admin123"];
const MIN_PASSWORD_CHARS: usize = 8;
const GENERATED_PASSWORD_CHARS: usize = 20;
const USERNAME_ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
const PASSWORD_ALPHABET: &[u8] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

/// Admin login material held in memory. The plain password is only ever
/// stored in the YAML file; the server keeps an Argon2 hash.
#[derive(Clone, Debug)]
pub struct AdminCreds {
    pub username: String,
    pub password_hash: String,
}

/// The same `config.yml` the rest of the settings come from.
pub fn config_path() -> PathBuf {
    PathBuf::from(crate::config::DEFAULT_CONFIG_FILE)
}

/// Loads the admin account, generating and persisting one on first run.
pub async fn bootstrap(path: &Path) -> Result<AdminCreds> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err).with_context(|| format!("read {}", path.display())),
    };
    let doc: Value = if text.trim().is_empty() {
        Value::Null
    } else {
        serde_yaml_ng::from_str(&text).with_context(|| format!("parse {}", path.display()))?
    };
    let admin = doc.get("admin");
    let mut username = scalar(admin.and_then(|a| a.get("username")));
    let mut password = scalar(admin.and_then(|a| a.get("password")));

    let mut generated = false;
    if username.trim().is_empty() {
        username = format!("adm_{}", random_string(8, USERNAME_ALPHABET));
        generated = true;
    }
    if PLACEHOLDERS.contains(&password.as_str()) {
        password = random_string(GENERATED_PASSWORD_CHARS, PASSWORD_ALPHABET);
        generated = true;
    }
    if !generated && password.chars().count() < MIN_PASSWORD_CHARS {
        bail!("config.yml 的 admin.password 太短，至少 {MIN_PASSWORD_CHARS} 位");
    }

    if generated {
        let updated = rewrite_admin_block(&text, &username, &password);
        write_config(path, &updated)?;
        tracing::warn!(
            path = %path.display(),
            username = %username,
            "generated admin credentials on first start; password written to the admin block of config.yml"
        );
    }

    let password_hash = hash_password(password)
        .await
        .map_err(|e| anyhow::anyhow!("hash admin password: {e}"))?;
    Ok(AdminCreds {
        username,
        password_hash,
    })
}

fn scalar(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn random_string(len: usize, alphabet: &[u8]) -> String {
    let mut rng = rand::rng();
    (0..len)
        .map(|_| alphabet[rng.random_range(0..alphabet.len())] as char)
        .collect()
}

fn yaml_quote(raw: &str) -> String {
    let escaped = raw.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

fn is_top_level(line: &str) -> bool {
    !line.is_empty()
        && !line.starts_with(' ')
        && !line.starts_with('\t')
        && !line.starts_with('#')
}

/// Replaces `username:` and `password:` inside the top-level `admin:` block,
/// inserting them when missing. Every other line of the file is kept as is.
pub fn rewrite_admin_block(text: &str, username: &str, password: &str) -> String {
    let user_line = format!("  username: {}", yaml_quote(username));
    let pass_line = format!("  password: {}", yaml_quote(password));
    let lines: Vec<&str> = text.lines().collect();

    let Some(start) = lines.iter().position(|l| l.starts_with("admin:")) else {
        let mut out = text.to_string();
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&format!("admin:\n{user_line}\n{pass_line}\n"));
        return out;
    };

    let end = lines[start + 1..]
        .iter()
        .position(|l| is_top_level(l))
        .map(|p| start + 1 + p)
        .unwrap_or(lines.len());

    // `admin: {}` or `admin: x` on the key line: drop the inline value and
    // rebuild the block from scratch.
    let key_rest = lines[start]["admin:".len()..].trim();
    let inline = !key_rest.is_empty() && !key_rest.starts_with('#');

    let mut block: Vec<String> = Vec::new();
    let mut has_user = false;
    let mut has_pass = false;
    if !inline {
        for line in &lines[start + 1..end] {
            let trimmed = line.trim_start();
            if line.starts_with(' ') && trimmed.starts_with("username:") {
                block.push(user_line.clone());
                has_user = true;
            } else if line.starts_with(' ') && trimmed.starts_with("password:") {
                block.push(pass_line.clone());
                has_pass = true;
            } else {
                block.push((*line).to_string());
            }
        }
    }
    let mut prefix = Vec::new();
    if !has_user {
        prefix.push(user_line);
    }
    if !has_pass {
        prefix.push(pass_line);
    }
    prefix.append(&mut block);

    let mut out: Vec<String> = lines[..start].iter().map(|s| s.to_string()).collect();
    out.push("admin:".to_string());
    out.extend(prefix);
    out.extend(lines[end..].iter().map(|s| s.to_string()));
    let mut joined = out.join("\n");
    if text.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

fn write_config(path: &Path, content: &str) -> Result<()> {
    let tmp = path.with_extension("yml.tmp");
    std::fs::write(&tmp, content).with_context(|| format!("write {}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))
            .with_context(|| format!("chmod {}", tmp.display()))?;
    }
    std::fs::rename(&tmp, path).with_context(|| format!("replace {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_placeholders_and_keeps_other_lines() {
        let text = "# header\nserver:\n  port: \"8080\"\n\nadmin:\n  # 注释\n  username: \"admin\"\n  password: \"\"\n\ntestAuth:\n  enabled: false\n";
        let out = rewrite_admin_block(text, "adm_x1", "Secret-Pass-123");
        assert!(out.contains("# header\nserver:\n  port: \"8080\"\n"));
        assert!(out.contains("  # 注释\n  username: \"adm_x1\"\n  password: \"Secret-Pass-123\"\n"));
        assert!(out.contains("\ntestAuth:\n  enabled: false\n"));
        assert!(!out.contains("password: \"\""));
    }

    #[test]
    fn inserts_missing_fields_and_creates_block() {
        let out = rewrite_admin_block("server:\n  port: 1\n", "u", "password1");
        assert!(out.ends_with("admin:\n  username: \"u\"\n  password: \"password1\"\n"));
        let out2 = rewrite_admin_block("admin:\n  username: \"\"\n", "u", "password1");
        assert!(out2.contains("  username: \"u\"\n"));
        assert!(out2.contains("  password: \"password1\"\n"));
        assert_eq!(out2.matches("username:").count(), 1, "no duplicate username line");
    }

    #[test]
    fn written_file_parses_back_with_quoted_values() {
        let out = rewrite_admin_block("admin:\n  username: \"\"\n  password: \"\"\n", "adm", "pa\"ss\\word");
        let doc: Value = serde_yaml_ng::from_str(&out).expect("valid yaml");
        assert_eq!(scalar(doc.get("admin").and_then(|a| a.get("password"))), "pa\"ss\\word");
    }

    #[tokio::test]
    async fn bootstrap_generates_once_then_reuses() {
        let dir = std::env::temp_dir().join(format!("admin-cfg-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.yml");
        std::fs::write(&path, "# keep me\nadmin:\n  username: \"\"\n  password: \"change-me\"\nother: 1\n").unwrap();

        let first = bootstrap(&path).await.expect("first boot");
        assert!(first.username.starts_with("adm_"));
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(written.starts_with("# keep me\n"));
        assert!(written.contains("other: 1"));
        let doc: Value = serde_yaml_ng::from_str(&written).unwrap();
        let pw = scalar(doc.get("admin").and_then(|a| a.get("password")));
        assert_eq!(pw.len(), GENERATED_PASSWORD_CHARS);

        let second = bootstrap(&path).await.expect("second boot");
        assert_eq!(second.username, first.username);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), written, "second boot must not rewrite");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
