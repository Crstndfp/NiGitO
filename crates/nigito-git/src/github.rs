use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use nigito_core::{
    CoreError, CoreResult, CreatePullRequestInput, HostedRepo, HostingProviderPort,
    PullRequestMergeMethod, PullRequestState, PullRequestSummary, RedactedSecret,
};
use serde::{Deserialize, Serialize};

use crate::command::{extract_stderr, run_git};

const GITHUB_API_BASE: &str = "https://api.github.com";

fn is_safe_github_slug(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && !segment.starts_with('-')
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Extracts `(owner, repo)` from a GitHub SSH or HTTPS remote URL.
#[must_use]
pub fn parse_github_owner_repo(remote_url: &str) -> Option<(String, String)> {
    let trimmed = remote_url.trim().trim_end_matches('/');

    let path_part = if let Some(rest) = trimmed.strip_prefix("git@github.com:") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("ssh://git@github.com/") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("https://") {
        let after_at = rest
            .split('/')
            .next()
            .and_then(|auth| auth.rsplit_once('@').map(|(_, h)| h))
            .or_else(|| rest.split('/').next())?;
        if !after_at.eq_ignore_ascii_case("github.com") {
            return None;
        }
        rest.split_once('/')?.1
    } else {
        return None;
    };

    let clean = path_part.strip_suffix(".git").unwrap_or(path_part);
    let mut parts = clean.split('/');
    let owner = parts.next()?.trim();
    let repo = parts.next()?.trim();
    if parts.next().is_some() {
        return None;
    }

    if is_safe_github_slug(owner) && is_safe_github_slug(repo) {
        Some((owner.to_string(), repo.to_string()))
    } else {
        None
    }
}

fn escape_curl_config_value(val: &str) -> String {
    val.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "")
}

/// Builds a `curl --config -` payload passed exclusively via `stdin` so the
/// GitHub PAT never appears in `argv` (`/proc/<pid>/cmdline`) or environment variables.
fn build_curl_stdin_config(
    method: &str,
    url: &str,
    token: &RedactedSecret,
    json_body: Option<&str>,
) -> String {
    let mut cfg = String::new();
    cfg.push_str(&format!("request = \"{}\"\n", escape_curl_config_value(method)));
    cfg.push_str(&format!("url = \"{}\"\n", escape_curl_config_value(url)));
    cfg.push_str(&format!(
        "header = \"Authorization: Bearer {}\"\n",
        escape_curl_config_value(token.expose_secret())
    ));
    cfg.push_str("header = \"Accept: application/vnd.github+json\"\n");
    cfg.push_str("header = \"X-GitHub-Api-Version: 2022-11-28\"\n");
    cfg.push_str("header = \"User-Agent: NiGiTo-Git-Client/0.1\"\n");
    if let Some(body) = json_body {
        cfg.push_str("header = \"Content-Type: application/json\"\n");
        cfg.push_str(&format!("data = \"{}\"\n", escape_curl_config_value(body)));
    }
    cfg
}

/// GitHub REST API v3 adapter implementing `HostingProviderPort` over system TLS (`curl` via `stdin` config).
#[derive(Debug, Default, Clone, Copy)]
pub struct GitHubProvider;

impl GitHubProvider {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    fn request_json(
        &self,
        method: &str,
        endpoint: &str,
        token: &RedactedSecret,
        json_body: Option<&str>,
    ) -> CoreResult<String> {
        let url = format!("{GITHUB_API_BASE}{endpoint}");
        let stdin_cfg = build_curl_stdin_config(method, &url, token, json_body);

        let mut child = Command::new("curl")
            .args([
                "--proto",
                "=https",
                "--tlsv1.2",
                "--connect-timeout",
                "10",
                "--max-time",
                "30",
                "--silent",
                "--show-error",
                "--write-out",
                "\n%{http_code}",
                "--config",
                "-",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|err| CoreError::RemoteFailed {
                operation: "github api".to_string(),
                reason: format!("failed to spawn curl: {err}"),
            })?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(stdin_cfg.as_bytes())
                .map_err(|err| CoreError::RemoteFailed {
                    operation: "github api".to_string(),
                    reason: format!("failed writing curl config stdin: {err}"),
                })?;
        }

        let output = child.wait_with_output().map_err(|err| CoreError::RemoteFailed {
            operation: "github api".to_string(),
            reason: format!("curl wait failed: {err}"),
        })?;

        if !output.status.success() {
            return Err(CoreError::RemoteFailed {
                operation: "github api".to_string(),
                reason: extract_stderr(&output),
            });
        }

        let raw = String::from_utf8_lossy(&output.stdout);
        let (body, code_str) = raw.rsplit_once('\n').unwrap_or((raw.as_ref(), "0"));
        let status_code: u16 = code_str.trim().parse().unwrap_or(0);

        if status_code == 401 || status_code == 403 {
            return Err(CoreError::AuthenticationRequired {
                host: "github.com".to_string(),
            });
        }

        if !(200..300).contains(&status_code) {
            let api_msg = serde_json::from_str::<GhErrorBody>(body)
                .ok()
                .and_then(|e| e.message)
                .unwrap_or_else(|| format!("GitHub API HTTP {status_code}"));
            return Err(CoreError::RemoteFailed {
                operation: format!("github {method} {endpoint}"),
                reason: api_msg,
            });
        }

        Ok(body.to_string())
    }
}

#[derive(Deserialize)]
struct GhErrorBody {
    message: Option<String>,
}

#[derive(Deserialize)]
struct GhOwner {
    login: String,
}

#[derive(Deserialize)]
struct GhRepo {
    full_name: String,
    name: String,
    owner: GhOwner,
    description: Option<String>,
    default_branch: Option<String>,
    ssh_url: String,
    clone_url: String,
    private: bool,
}

#[derive(Deserialize)]
struct GhBranchRef {
    #[serde(rename = "ref")]
    ref_name: String,
}

#[derive(Deserialize)]
struct GhPullRequest {
    number: u64,
    title: String,
    body: Option<String>,
    state: String,
    draft: Option<bool>,
    html_url: String,
    user: Option<GhOwner>,
    head: GhBranchRef,
    base: GhBranchRef,
}

impl From<GhPullRequest> for PullRequestSummary {
    fn from(pr: GhPullRequest) -> Self {
        let state = match pr.state.as_str() {
            "open" => PullRequestState::Open,
            "merged" => PullRequestState::Merged,
            _ => PullRequestState::Closed,
        };
        Self {
            number: pr.number,
            title: pr.title,
            body: pr.body.filter(|b| !b.trim().is_empty()),
            state,
            author: pr.user.map(|u| u.login).unwrap_or_else(|| "unknown".to_string()),
            head_branch: pr.head.ref_name,
            base_branch: pr.base.ref_name,
            is_draft: pr.draft.unwrap_or(false),
            html_url: pr.html_url,
        }
    }
}

#[derive(Serialize)]
struct GhCreatePrPayload<'a> {
    title: &'a str,
    body: &'a str,
    head: &'a str,
    base: &'a str,
    draft: bool,
}

#[derive(Serialize)]
struct GhMergePrPayload<'a> {
    merge_method: &'a str,
}

impl HostingProviderPort for GitHubProvider {
    fn provider_name(&self) -> &'static str {
        "GitHub"
    }

    fn list_workspace_repos(&self, token: &RedactedSecret) -> CoreResult<Vec<HostedRepo>> {
        let body = self.request_json(
            "GET",
            "/user/repos?per_page=100&sort=updated&affiliation=owner,collaborator,organization_member",
            token,
            None,
        )?;
        let parsed: Vec<GhRepo> = serde_json::from_str(&body).map_err(|err| {
            CoreError::RemoteFailed {
                operation: "github list repos".to_string(),
                reason: format!("invalid JSON from GitHub: {err}"),
            }
        })?;

        Ok(parsed
            .into_iter()
            .map(|r| HostedRepo {
                full_name: r.full_name,
                name: r.name,
                owner: r.owner.login,
                description: r.description.filter(|d| !d.trim().is_empty()),
                default_branch: r.default_branch.unwrap_or_else(|| "main".to_string()),
                ssh_url: r.ssh_url,
                https_url: r.clone_url,
                is_private: r.private,
            })
            .collect())
    }

    fn list_pull_requests(
        &self,
        token: &RedactedSecret,
        owner: &str,
        repo: &str,
    ) -> CoreResult<Vec<PullRequestSummary>> {
        if !is_safe_github_slug(owner) || !is_safe_github_slug(repo) {
            return Err(CoreError::SecurityBlocked(
                "invalid GitHub owner or repository name".to_string(),
            ));
        }
        let endpoint = format!("/repos/{owner}/{repo}/pulls?state=open&per_page=50");
        let body = self.request_json("GET", &endpoint, token, None)?;
        let parsed: Vec<GhPullRequest> = serde_json::from_str(&body).map_err(|err| {
            CoreError::RemoteFailed {
                operation: "github list pulls".to_string(),
                reason: format!("invalid JSON from GitHub: {err}"),
            }
        })?;
        Ok(parsed.into_iter().map(PullRequestSummary::from).collect())
    }

    fn create_pull_request(
        &self,
        token: &RedactedSecret,
        owner: &str,
        repo: &str,
        input: &CreatePullRequestInput,
    ) -> CoreResult<PullRequestSummary> {
        if !is_safe_github_slug(owner) || !is_safe_github_slug(repo) {
            return Err(CoreError::SecurityBlocked(
                "invalid GitHub owner or repository name".to_string(),
            ));
        }
        if input.title.trim().is_empty() {
            return Err(CoreError::GitWriteFailed(
                "Pull Request title cannot be empty".to_string(),
            ));
        }
        let payload = GhCreatePrPayload {
            title: input.title.trim(),
            body: input.body.as_deref().unwrap_or(""),
            head: input.head_branch.trim(),
            base: input.base_branch.trim(),
            draft: input.draft,
        };
        let json = serde_json::to_string(&payload).map_err(|err| CoreError::RemoteFailed {
            operation: "github create pr".to_string(),
            reason: err.to_string(),
        })?;
        let endpoint = format!("/repos/{owner}/{repo}/pulls");
        let resp = self.request_json("POST", &endpoint, token, Some(&json))?;
        let pr: GhPullRequest =
            serde_json::from_str(&resp).map_err(|err| CoreError::RemoteFailed {
                operation: "github create pr".to_string(),
                reason: format!("invalid PR JSON response: {err}"),
            })?;
        Ok(PullRequestSummary::from(pr))
    }

    fn merge_pull_request(
        &self,
        token: &RedactedSecret,
        owner: &str,
        repo: &str,
        number: u64,
        method: PullRequestMergeMethod,
    ) -> CoreResult<()> {
        if !is_safe_github_slug(owner) || !is_safe_github_slug(repo) {
            return Err(CoreError::SecurityBlocked(
                "invalid GitHub owner or repository name".to_string(),
            ));
        }
        let method_str = match method {
            PullRequestMergeMethod::Squash => "squash",
            PullRequestMergeMethod::Merge => "merge",
            PullRequestMergeMethod::Rebase => "rebase",
        };
        let json = serde_json::to_string(&GhMergePrPayload {
            merge_method: method_str,
        })
        .map_err(|err| CoreError::RemoteFailed {
            operation: "github merge pr".to_string(),
            reason: err.to_string(),
        })?;
        let endpoint = format!("/repos/{owner}/{repo}/pulls/{number}/merge");
        let _ = self.request_json("PUT", &endpoint, token, Some(&json))?;
        Ok(())
    }
}

/// Fetches a GitHub Pull Request head ref (`pull/<N>/head`) into local branch `pr-<N>` and checks it out.
pub fn checkout_github_pr(repo_path: &Path, remote_name: &str, pr_number: u64) -> CoreResult<String> {
    let trimmed_remote = remote_name.trim();
    if trimmed_remote.is_empty() || trimmed_remote.starts_with('-') {
        return Err(CoreError::SecurityBlocked("invalid remote name".to_string()));
    }
    let local_branch = format!("pr-{pr_number}");
    let refspec = format!("+pull/{pr_number}/head:refs/heads/{local_branch}");

    let fetch = run_git(repo_path, &["fetch", "--", trimmed_remote, &refspec])?;
    if !fetch.status.success() {
        return Err(CoreError::RemoteFailed {
            operation: format!("fetch PR #{pr_number}"),
            reason: extract_stderr(&fetch),
        });
    }

    let co = run_git(repo_path, &["checkout", &local_branch, "--"])?;
    if !co.status.success() {
        return Err(CoreError::GitWriteFailed(format!(
            "failed to checkout '{local_branch}': {}",
            extract_stderr(&co)
        )));
    }
    Ok(local_branch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_owner_and_repo_from_ssh_and_https_urls() {
        assert_eq!(
            parse_github_owner_repo("git@github.com:cflores/NiGiTo.git"),
            Some(("cflores".to_string(), "NiGiTo".to_string()))
        );
        assert_eq!(
            parse_github_owner_repo("https://github.com/zed-industries/gpui"),
            Some(("zed-industries".to_string(), "gpui".to_string()))
        );
        assert_eq!(
            parse_github_owner_repo("ssh://git@github.com/org/private-app.git"),
            Some(("org".to_string(), "private-app".to_string()))
        );
        assert_eq!(
            parse_github_owner_repo("https://dev.azure.com/org/proj/_git/repo"),
            None
        );
        assert_eq!(
            parse_github_owner_repo("git@github.com:../evil/repo.git"),
            None
        );
    }

    #[test]
    fn deserializes_github_pr_and_builds_safe_curl_stdin_config() {
        let pr_json = r#"{
            "number": 42,
            "title": "feat: add GPUI graph",
            "body": "Implements virtualized Bezier DAG.",
            "state": "open",
            "draft": false,
            "html_url": "https://github.com/org/NiGiTo/pull/42",
            "user": { "login": "cflores" },
            "head": { "ref": "feature/002-phase2-core" },
            "base": { "ref": "develop" }
        }"#;
        let parsed: GhPullRequest = serde_json::from_str(pr_json).unwrap();
        let summary = PullRequestSummary::from(parsed);
        assert_eq!(summary.number, 42);
        assert_eq!(summary.author, "cflores");
        assert_eq!(summary.head_branch, "feature/002-phase2-core");
        assert_eq!(summary.base_branch, "develop");
        assert_eq!(summary.state, PullRequestState::Open);

        let token = RedactedSecret::new("ghp_demo_token");
        let cfg = build_curl_stdin_config("GET", "https://api.github.com/user/repos", &token, None);
        assert!(cfg.contains("Authorization: Bearer ghp_demo_token"));
        assert!(cfg.contains("X-GitHub-Api-Version: 2022-11-28"));
    }
}
