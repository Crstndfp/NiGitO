use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use nigito_core::RedactedSecret;

fn fnv1a_64(input: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in input.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Deterministic 2-letter author initials for the circular avatar fallback badge.
#[must_use]
pub fn author_initials(name: &str) -> String {
    let parts: Vec<&str> = name.split_whitespace().filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        [] => "?".to_string(),
        [single] => single
            .chars()
            .take(2)
            .collect::<String>()
            .to_ascii_uppercase(),
        [first, .., last] => {
            let mut out = String::with_capacity(2);
            if let Some(c) = first.chars().next() {
                out.push(c.to_ascii_uppercase());
            }
            if let Some(c) = last.chars().next() {
                out.push(c.to_ascii_uppercase());
            }
            out
        }
    }
}

/// Deterministic color lane index derived from the author's normalized email.
#[must_use]
pub fn author_color_index(email: &str) -> usize {
    (fnv1a_64(&email.trim().to_ascii_lowercase()) as usize) % 8
}

/// Extracts the GitHub username from a `users.noreply.github.com` commit email.
#[must_use]
pub fn github_noreply_username(email: &str) -> Option<String> {
    let norm = email.trim().to_ascii_lowercase();
    let local = norm.strip_suffix("@users.noreply.github.com")?;
    let user = local.rsplit_once('+').map(|(_, u)| u).unwrap_or(local);
    let valid = !user.is_empty()
        && user
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    valid.then(|| user.to_string())
}

#[must_use]
pub fn avatar_cache_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CACHE_HOME")
        && !xdg.trim().is_empty()
    {
        return PathBuf::from(xdg).join("nigito").join("avatars");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home)
            .join(".cache")
            .join("nigito")
            .join("avatars");
    }
    std::env::temp_dir().join("nigito-avatars")
}

#[must_use]
pub fn avatar_cache_path(email: &str) -> PathBuf {
    let norm = email.trim().to_ascii_lowercase();
    avatar_cache_dir().join(format!("{:016x}.png", fnv1a_64(&norm)))
}

fn download_png_to_cache(url: &str, dest: &PathBuf) -> Option<PathBuf> {
    if !url.starts_with("https://") {
        return None;
    }
    if let Some(parent) = dest.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = dest.with_extension("png.tmp");
    let status = Command::new("curl")
        .args([
            "--proto",
            "=https",
            "--tlsv1.2",
            "--connect-timeout",
            "5",
            "--max-time",
            "10",
            "-fsSL",
            "-o",
        ])
        .arg(&tmp)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()?;

    if status.success()
        && fs::metadata(&tmp).map(|m| m.len() > 64).unwrap_or(false)
        && fs::rename(&tmp, dest).is_ok()
    {
        Some(dest.clone())
    } else {
        let _ = fs::remove_file(&tmp);
        None
    }
}

fn lookup_github_avatar_url_by_email(email: &str, pat: &RedactedSecret) -> Option<String> {
    let encoded_email = nigito_git::hosting::url_encode_segment(email.trim());
    let url = format!("https://api.github.com/search/users?q={encoded_email}+in:email&per_page=1");
    let cfg = format!(
        "request = \"GET\"\nurl = \"{url}\"\nheader = \"Authorization: Bearer {}\"\nheader = \"Accept: application/vnd.github+json\"\nheader = \"User-Agent: NiGiTo-Git-Client/0.1\"\n",
        pat.expose_secret().replace('\\', "\\\\").replace('"', "\\\"")
    );

    let mut child = Command::new("curl")
        .args([
            "--proto",
            "=https",
            "--tlsv1.2",
            "--connect-timeout",
            "5",
            "--max-time",
            "10",
            "-fsS",
            "--config",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(cfg.as_bytes());
    }

    let output = child.wait_with_output().ok()?;
    if !output.status.success() {
        return None;
    }
    let body = String::from_utf8_lossy(&output.stdout);
    // Lightweight extraction of `"avatar_url":"https://..."` without requiring extra JSON structs.
    let marker = "\"avatar_url\"";
    let idx = body.find(marker)?;
    let after = &body[idx + marker.len()..];
    let q1 = after.find('"')?;
    let rest = &after[q1 + 1..];
    let q2 = rest.find('"')?;
    let raw_url = &rest[..q2];
    if raw_url.starts_with("https://") {
        let sep = if raw_url.contains('?') { '&' } else { '?' };
        Some(format!("{raw_url}{sep}s=40"))
    } else {
        None
    }
}

/// Resolves and caches a GitHub author avatar PNG on disk (`~/.cache/nigito/avatars/<hash>.png`).
pub fn fetch_github_avatar_to_cache(
    email: &str,
    github_pat: Option<&RedactedSecret>,
) -> Option<PathBuf> {
    let dest = avatar_cache_path(email);
    if fs::metadata(&dest).map(|m| m.len() > 64).unwrap_or(false) {
        return Some(dest);
    }

    if let Some(username) = github_noreply_username(email) {
        let url = format!("https://github.com/{username}.png?size=40");
        return download_png_to_cache(&url, &dest);
    }

    if let Some(pat) = github_pat
        && let Some(avatar_url) = lookup_github_avatar_url_by_email(email, pat)
    {
        return download_png_to_cache(&avatar_url, &dest);
    }

    None
}

/// In-memory avatar lookup cache owned by `NiGiToShell` so rendering stays O(1) and non-blocking.
#[derive(Debug, Default)]
pub struct AvatarCache {
    resolved: HashMap<String, Option<PathBuf>>,
    in_flight: HashSet<String>,
}

impl AvatarCache {
    #[must_use]
    pub fn get(&self, email: &str) -> Option<&PathBuf> {
        let norm = email.trim().to_ascii_lowercase();
        self.resolved.get(&norm).and_then(|v| v.as_ref())
    }

    #[must_use]
    pub fn needs_fetch(&self, email: &str) -> bool {
        let norm = email.trim().to_ascii_lowercase();
        !norm.is_empty() && !self.resolved.contains_key(&norm) && !self.in_flight.contains(&norm)
    }

    pub fn mark_in_flight(&mut self, email: &str) {
        self.in_flight.insert(email.trim().to_ascii_lowercase());
    }

    pub fn insert_result(&mut self, email: &str, path: Option<PathBuf>) {
        let norm = email.trim().to_ascii_lowercase();
        self.in_flight.remove(&norm);
        self.resolved.insert(norm, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_noreply_usernames_and_initials() {
        assert_eq!(
            github_noreply_username("123456+cflores@users.noreply.github.com"),
            Some("cflores".to_string())
        );
        assert_eq!(
            github_noreply_username("octocat@users.noreply.github.com"),
            Some("octocat".to_string())
        );
        assert_eq!(github_noreply_username("dev@example.com"), None);

        assert_eq!(author_initials("Carlos Flores"), "CF");
        assert_eq!(author_initials("octocat"), "OC");
    }
}
