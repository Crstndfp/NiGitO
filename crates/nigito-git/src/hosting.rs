use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use nigito_core::{
    CoreError, CoreResult, CreatePullRequestInput, HostedRepo, HostedRepoRef, HostingProviderKind,
    HostingProviderPort, PullRequestMergeMethod, PullRequestState, PullRequestSummary,
    RedactedSecret,
};
use serde::{Deserialize, Serialize};

use crate::command::{extract_stderr, run_git};
use crate::github::{GitHubProvider, checkout_github_pr, parse_github_owner_repo};

const GITLAB_API_BASE: &str = "https://gitlab.com/api/v4";
const AZURE_DEVOPS_API_VERSION: &str = "7.1";

fn remote_err(operation: &'static str, reason: impl Into<String>) -> CoreError {
    CoreError::RemoteFailed {
        operation: operation.to_string(),
        reason: reason.into(),
    }
}

fn is_safe_slug(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && !segment.starts_with('-')
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Pure-Rust RFC 4648 Base64 encoder (used for Azure DevOps Basic PAT auth without extra crates).
#[must_use]
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;

        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Percent-encodes a path segment (`group/subgroup/repo` -> `group%2Fsubgroup%2Frepo`) for GitLab API.
#[must_use]
pub fn url_encode_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Detects the hosting provider (`GitHub`, `GitLab`, `AzureDevOps`) and `(owner, repo)` from any SSH or HTTPS remote URL.
#[must_use]
pub fn detect_hosted_repo(remote_url: &str) -> Option<HostedRepoRef> {
    if let Some((owner, repo)) = parse_github_owner_repo(remote_url) {
        return Some(HostedRepoRef {
            provider: HostingProviderKind::GitHub,
            owner,
            repo,
        });
    }
    if let Some((owner, repo)) = parse_gitlab_owner_repo(remote_url) {
        return Some(HostedRepoRef {
            provider: HostingProviderKind::GitLab,
            owner,
            repo,
        });
    }
    if let Some((owner, repo)) = parse_azure_devops_owner_repo(remote_url) {
        return Some(HostedRepoRef {
            provider: HostingProviderKind::AzureDevOps,
            owner,
            repo,
        });
    }
    None
}

/// Extracts `(namespace/group, repo)` from GitLab SSH or HTTPS remote URLs (supports nested subgroups).
#[must_use]
pub fn parse_gitlab_owner_repo(remote_url: &str) -> Option<(String, String)> {
    let trimmed = remote_url.trim().trim_end_matches('/');
    let path_part = if let Some(rest) = trimmed.strip_prefix("git@gitlab.com:") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("ssh://git@gitlab.com/") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("https://") {
        let host = rest
            .split('/')
            .next()
            .and_then(|auth| auth.rsplit_once('@').map(|(_, h)| h))
            .or_else(|| rest.split('/').next())?;
        if !host.eq_ignore_ascii_case("gitlab.com") {
            return None;
        }
        rest.split_once('/')?.1
    } else {
        return None;
    };

    let clean = path_part.strip_suffix(".git").unwrap_or(path_part);
    let (group, repo) = clean.rsplit_once('/')?;
    if group.is_empty() || !is_safe_slug(repo) {
        return None;
    }
    if !group.split('/').all(is_safe_slug) {
        return None;
    }
    Some((group.to_string(), repo.to_string()))
}

/// Extracts `("org/project", "repo")` from Azure DevOps HTTPS or SSH (`ssh.dev.azure.com:v3/...`) URLs.
#[must_use]
pub fn parse_azure_devops_owner_repo(remote_url: &str) -> Option<(String, String)> {
    let trimmed = remote_url.trim().trim_end_matches('/');

    if let Some(rest) = trimmed
        .strip_prefix("git@ssh.dev.azure.com:v3/")
        .or_else(|| trimmed.strip_prefix("ssh://git@ssh.dev.azure.com/v3/"))
    {
        let clean = rest.strip_suffix(".git").unwrap_or(rest);
        let mut parts = clean.split('/');
        let org = parts.next()?.trim();
        let project = parts.next()?.trim();
        let repo = parts.next()?.trim();
        if parts.next().is_some() {
            return None;
        }
        if is_safe_slug(org) && is_safe_slug(project) && is_safe_slug(repo) {
            return Some((format!("{org}/{project}"), repo.to_string()));
        }
        return None;
    }

    if let Some(rest) = trimmed.strip_prefix("https://") {
        let host = rest
            .split('/')
            .next()
            .and_then(|auth| auth.rsplit_once('@').map(|(_, h)| h))
            .or_else(|| rest.split('/').next())?;
        if !host.eq_ignore_ascii_case("dev.azure.com") {
            return None;
        }
        let path = rest.split_once('/')?.1;
        let clean = path.strip_suffix(".git").unwrap_or(path);
        let parts: Vec<&str> = clean.split('/').collect();
        // Format: `{org}/{project}/_git/{repo}`
        if parts.len() == 4 && parts[2] == "_git" {
            let (org, project, repo) = (parts[0], parts[1], parts[3]);
            if is_safe_slug(org) && is_safe_slug(project) && is_safe_slug(repo) {
                return Some((format!("{org}/{project}"), repo.to_string()));
            }
        }
    }

    None
}

enum CurlAuthHeader<'a> {
    PrivateToken(&'a RedactedSecret),
    BasicEmptyUser(&'a RedactedSecret),
}

fn escape_curl_value(val: &str) -> String {
    val.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "")
}

/// Executes an HTTPS JSON request using `curl --config -` over `stdin` so PATs never enter `argv` or env vars.
fn curl_https_json(
    provider_host: &str,
    method: &str,
    url: &str,
    auth: CurlAuthHeader<'_>,
    json_body: Option<&str>,
) -> CoreResult<String> {
    let mut cfg = String::new();
    cfg.push_str(&format!("request = \"{}\"\n", escape_curl_value(method)));
    cfg.push_str(&format!("url = \"{}\"\n", escape_curl_value(url)));
    match auth {
        CurlAuthHeader::PrivateToken(secret) => {
            cfg.push_str(&format!(
                "header = \"PRIVATE-TOKEN: {}\"\n",
                escape_curl_value(secret.expose_secret())
            ));
        }
        CurlAuthHeader::BasicEmptyUser(secret) => {
            let raw = format!(":{}", secret.expose_secret());
            let encoded = base64_encode(raw.as_bytes());
            cfg.push_str(&format!("header = \"Authorization: Basic {encoded}\"\n"));
        }
    }
    cfg.push_str("header = \"Accept: application/json\"\n");
    cfg.push_str("header = \"User-Agent: NiGiTo-Git-Client/0.1\"\n");
    if let Some(body) = json_body {
        cfg.push_str("header = \"Content-Type: application/json\"\n");
        cfg.push_str(&format!("data = \"{}\"\n", escape_curl_value(body)));
    }

    let mut child = Command::new("curl")
        .args([
            "--proto",
            "=https",
            "--tlsv1.2",
            "--connect-timeout",
            "15",
            "--max-time",
            "30",
            "-sS",
            "-w",
            "\n%{http_code}",
            "--config",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| remote_err("hosting api", format!("failed to launch curl: {err}")))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(cfg.as_bytes()).map_err(|err| {
            remote_err(
                "hosting api",
                format!("failed to pipe request config to curl: {err}"),
            )
        })?;
    }

    let output = child.wait_with_output().map_err(|err| {
        remote_err("hosting api", format!("failed waiting for curl response: {err}"))
    })?;

    if !output.status.success() {
        return Err(remote_err(
            "hosting api",
            format!(
                "HTTPS request to {provider_host} failed: {}",
                extract_stderr(&output)
            ),
        ));
    }

    let raw = String::from_utf8_lossy(&output.stdout);
    let (body, status_str) = raw.rsplit_once('\n').unwrap_or((raw.as_ref(), "0"));
    let status: u16 = status_str.trim().parse().unwrap_or(0);

    if status == 401 || status == 403 {
        return Err(CoreError::AuthenticationRequired {
            host: provider_host.to_string(),
        });
    }
    if !(200..300).contains(&status) {
        let snippet = body.trim().chars().take(240).collect::<String>();
        return Err(remote_err(
            "hosting api",
            format!("{provider_host} API returned HTTP {status}: {snippet}"),
        ));
    }

    Ok(body.to_string())
}

// --- GitLab Provider (`gitlab.com/api/v4`) ---

#[derive(Debug, Default, Clone, Copy)]
pub struct GitLabProvider;

impl GitLabProvider {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

#[derive(Debug, Deserialize)]
struct GlProjectPayload {
    path_with_namespace: String,
    path: String,
    description: Option<String>,
    default_branch: Option<String>,
    ssh_url_to_repo: String,
    http_url_to_repo: String,
    visibility: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GlMrAuthor {
    username: String,
}

#[derive(Debug, Deserialize)]
struct GlMergeRequestPayload {
    iid: u64,
    title: String,
    description: Option<String>,
    state: String,
    #[serde(default)]
    draft: bool,
    source_branch: String,
    target_branch: String,
    web_url: String,
    author: GlMrAuthor,
}

impl From<GlMergeRequestPayload> for PullRequestSummary {
    fn from(mr: GlMergeRequestPayload) -> Self {
        let state = match mr.state.as_str() {
            "opened" => PullRequestState::Open,
            "merged" => PullRequestState::Merged,
            _ => PullRequestState::Closed,
        };
        Self {
            number: mr.iid,
            title: mr.title,
            body: mr.description,
            state,
            author: mr.author.username,
            head_branch: mr.source_branch,
            base_branch: mr.target_branch,
            is_draft: mr.draft,
            html_url: mr.web_url,
        }
    }
}

#[derive(Debug, Serialize)]
struct GlCreateMrBody<'a> {
    title: String,
    description: &'a str,
    source_branch: &'a str,
    target_branch: &'a str,
}

#[derive(Debug, Serialize)]
struct GlMergeMrBody {
    squash: bool,
}

impl HostingProviderPort for GitLabProvider {
    fn provider_name(&self) -> &'static str {
        "GitLab"
    }

    fn list_workspace_repos(&self, token: &RedactedSecret) -> CoreResult<Vec<HostedRepo>> {
        let url = format!(
            "{GITLAB_API_BASE}/projects?membership=true&simple=true&per_page=50&order_by=last_activity_at"
        );
        let body = curl_https_json(
            "gitlab.com",
            "GET",
            &url,
            CurlAuthHeader::PrivateToken(token),
            None,
        )?;
        let projects: Vec<GlProjectPayload> = serde_json::from_str(&body).map_err(|err| {
            remote_err("gitlab list repos", format!("failed to parse GitLab projects JSON: {err}"))
        })?;

        Ok(projects
            .into_iter()
            .map(|p| {
                let owner = p
                    .path_with_namespace
                    .rsplit_once('/')
                    .map(|(g, _)| g.to_string())
                    .unwrap_or_default();
                HostedRepo {
                    full_name: p.path_with_namespace,
                    name: p.path,
                    owner,
                    description: p.description.filter(|d| !d.trim().is_empty()),
                    default_branch: p.default_branch.unwrap_or_else(|| "main".to_string()),
                    ssh_url: p.ssh_url_to_repo,
                    https_url: p.http_url_to_repo,
                    is_private: p.visibility.as_deref() != Some("public"),
                }
            })
            .collect())
    }

    fn list_pull_requests(
        &self,
        token: &RedactedSecret,
        owner: &str,
        repo: &str,
    ) -> CoreResult<Vec<PullRequestSummary>> {
        let project_id = url_encode_segment(&format!("{owner}/{repo}"));
        let url = format!("{GITLAB_API_BASE}/projects/{project_id}/merge_requests?state=opened&per_page=50");
        let body = curl_https_json(
            "gitlab.com",
            "GET",
            &url,
            CurlAuthHeader::PrivateToken(token),
            None,
        )?;
        let mrs: Vec<GlMergeRequestPayload> = serde_json::from_str(&body).map_err(|err| {
            remote_err(
                "gitlab list mrs",
                format!("failed to parse GitLab merge requests JSON: {err}"),
            )
        })?;
        Ok(mrs.into_iter().map(PullRequestSummary::from).collect())
    }

    fn create_pull_request(
        &self,
        token: &RedactedSecret,
        owner: &str,
        repo: &str,
        input: &CreatePullRequestInput,
    ) -> CoreResult<PullRequestSummary> {
        let project_id = url_encode_segment(&format!("{owner}/{repo}"));
        let url = format!("{GITLAB_API_BASE}/projects/{project_id}/merge_requests");
        let title = if input.draft && !input.title.starts_with("Draft:") {
            format!("Draft: {}", input.title.trim())
        } else {
            input.title.trim().to_string()
        };
        let payload = GlCreateMrBody {
            title,
            description: input.body.as_deref().unwrap_or(""),
            source_branch: input.head_branch.trim(),
            target_branch: input.base_branch.trim(),
        };
        let json = serde_json::to_string(&payload).map_err(|err| {
            remote_err("gitlab create mr", format!("failed to serialize GitLab MR body: {err}"))
        })?;
        let body = curl_https_json(
            "gitlab.com",
            "POST",
            &url,
            CurlAuthHeader::PrivateToken(token),
            Some(&json),
        )?;
        let created: GlMergeRequestPayload = serde_json::from_str(&body).map_err(|err| {
            remote_err("gitlab create mr", format!("failed to parse created GitLab MR: {err}"))
        })?;
        Ok(PullRequestSummary::from(created))
    }

    fn merge_pull_request(
        &self,
        token: &RedactedSecret,
        owner: &str,
        repo: &str,
        number: u64,
        method: PullRequestMergeMethod,
    ) -> CoreResult<()> {
        let project_id = url_encode_segment(&format!("{owner}/{repo}"));
        let url = format!("{GITLAB_API_BASE}/projects/{project_id}/merge_requests/{number}/merge");
        let payload = GlMergeMrBody {
            squash: matches!(method, PullRequestMergeMethod::Squash),
        };
        let json = serde_json::to_string(&payload).map_err(|err| {
            remote_err("gitlab merge mr", format!("failed to serialize GitLab merge body: {err}"))
        })?;
        let _ = curl_https_json(
            "gitlab.com",
            "PUT",
            &url,
            CurlAuthHeader::PrivateToken(token),
            Some(&json),
        )?;
        Ok(())
    }
}

// --- Azure DevOps Provider (`dev.azure.com/{org}/{project}/_apis/git`) ---

#[derive(Debug, Default, Clone, Copy)]
pub struct AzureDevOpsProvider;

impl AzureDevOpsProvider {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Lists all Git repositories across an Azure DevOps organization (`dev.azure.com/{org}`).
    pub fn list_org_repos(
        &self,
        token: &RedactedSecret,
        org: &str,
    ) -> CoreResult<Vec<HostedRepo>> {
        let clean_org = org.trim();
        if !is_safe_slug(clean_org) {
            return Err(remote_err(
                "azure devops list repos",
                "Enter a valid Azure DevOps organization name (e.g. 'my-org')",
            ));
        }
        let url = format!(
            "https://dev.azure.com/{clean_org}/_apis/git/repositories?api-version={AZURE_DEVOPS_API_VERSION}"
        );
        let body = curl_https_json(
            "dev.azure.com",
            "GET",
            &url,
            CurlAuthHeader::BasicEmptyUser(token),
            None,
        )?;
        let resp: AdoListResponse<AdoRepoPayload> = serde_json::from_str(&body).map_err(|err| {
            remote_err(
                "azure devops list repos",
                format!("failed to parse Azure DevOps repos JSON: {err}"),
            )
        })?;

        Ok(resp
            .value
            .into_iter()
            .map(|r| {
                let project = r.project.name;
                let default_branch = r
                    .default_branch
                    .as_deref()
                    .and_then(|b| b.strip_prefix("refs/heads/"))
                    .unwrap_or("main")
                    .to_string();
                HostedRepo {
                    full_name: format!("{clean_org}/{project}/{}", r.name),
                    name: r.name,
                    owner: format!("{clean_org}/{project}"),
                    description: r.project.description.filter(|d| !d.trim().is_empty()),
                    default_branch,
                    ssh_url: r.ssh_url.unwrap_or_default(),
                    https_url: r.remote_url,
                    is_private: true,
                }
            })
            .collect())
    }
}

#[derive(Debug, Deserialize)]
struct AdoListResponse<T> {
    value: Vec<T>,
}

#[derive(Debug, Deserialize)]
struct AdoProjectRef {
    name: String,
    description: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AdoRepoPayload {
    name: String,
    project: AdoProjectRef,
    default_branch: Option<String>,
    remote_url: String,
    ssh_url: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AdoCreatorRef {
    display_name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AdoPullRequestPayload {
    pull_request_id: u64,
    title: String,
    description: Option<String>,
    status: String,
    #[serde(default)]
    is_draft: bool,
    source_ref_name: String,
    target_ref_name: String,
    created_by: AdoCreatorRef,
}

impl AdoPullRequestPayload {
    fn into_summary(self, org_project: &str, repo: &str) -> PullRequestSummary {
        let state = match self.status.as_str() {
            "active" => PullRequestState::Open,
            "completed" => PullRequestState::Merged,
            _ => PullRequestState::Closed,
        };
        let head_branch = self
            .source_ref_name
            .strip_prefix("refs/heads/")
            .unwrap_or(&self.source_ref_name)
            .to_string();
        let base_branch = self
            .target_ref_name
            .strip_prefix("refs/heads/")
            .unwrap_or(&self.target_ref_name)
            .to_string();
        let html_url = format!(
            "https://dev.azure.com/{org_project}/_git/{repo}/pullrequest/{}",
            self.pull_request_id
        );
        PullRequestSummary {
            number: self.pull_request_id,
            title: self.title,
            body: self.description,
            state,
            author: self.created_by.display_name,
            head_branch,
            base_branch,
            is_draft: self.is_draft,
            html_url,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AdoCreatePrBody {
    title: String,
    description: String,
    source_ref_name: String,
    target_ref_name: String,
    is_draft: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AdoCompletionOptions {
    merge_strategy: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AdoCompletePrBody {
    status: &'static str,
    completion_options: AdoCompletionOptions,
}

fn split_ado_org_project(owner: &str) -> CoreResult<(&str, &str)> {
    let (org, project) = owner.split_once('/').ok_or_else(|| {
        remote_err(
            "azure devops",
            format!("invalid Azure DevOps owner '{owner}' (expected 'org/project')"),
        )
    })?;
    if !is_safe_slug(org) || !is_safe_slug(project) {
        return Err(remote_err(
            "azure devops",
            format!("unsafe Azure DevOps org/project '{owner}'"),
        ));
    }
    Ok((org, project))
}

impl HostingProviderPort for AzureDevOpsProvider {
    fn provider_name(&self) -> &'static str {
        "Azure DevOps"
    }

    fn list_workspace_repos(&self, _token: &RedactedSecret) -> CoreResult<Vec<HostedRepo>> {
        Err(remote_err(
            "azure devops list repos",
            "Specify an Azure DevOps organization name to sync repositories",
        ))
    }

    fn list_pull_requests(
        &self,
        token: &RedactedSecret,
        owner: &str,
        repo: &str,
    ) -> CoreResult<Vec<PullRequestSummary>> {
        let (org, project) = split_ado_org_project(owner)?;
        let url = format!(
            "https://dev.azure.com/{org}/{project}/_apis/git/repositories/{repo}/pullrequests?searchCriteria.status=active&api-version={AZURE_DEVOPS_API_VERSION}"
        );
        let body = curl_https_json(
            "dev.azure.com",
            "GET",
            &url,
            CurlAuthHeader::BasicEmptyUser(token),
            None,
        )?;
        let resp: AdoListResponse<AdoPullRequestPayload> =
            serde_json::from_str(&body).map_err(|err| {
                remote_err(
                    "azure devops list prs",
                    format!("failed to parse Azure DevOps PRs JSON: {err}"),
                )
            })?;
        Ok(resp
            .value
            .into_iter()
            .map(|pr| pr.into_summary(owner, repo))
            .collect())
    }

    fn create_pull_request(
        &self,
        token: &RedactedSecret,
        owner: &str,
        repo: &str,
        input: &CreatePullRequestInput,
    ) -> CoreResult<PullRequestSummary> {
        let (org, project) = split_ado_org_project(owner)?;
        let url = format!(
            "https://dev.azure.com/{org}/{project}/_apis/git/repositories/{repo}/pullrequests?api-version={AZURE_DEVOPS_API_VERSION}"
        );
        let payload = AdoCreatePrBody {
            title: input.title.trim().to_string(),
            description: input.body.clone().unwrap_or_default(),
            source_ref_name: format!("refs/heads/{}", input.head_branch.trim()),
            target_ref_name: format!("refs/heads/{}", input.base_branch.trim()),
            is_draft: input.draft,
        };
        let json = serde_json::to_string(&payload).map_err(|err| {
            remote_err(
                "azure devops create pr",
                format!("failed to serialize Azure DevOps PR body: {err}"),
            )
        })?;
        let body = curl_https_json(
            "dev.azure.com",
            "POST",
            &url,
            CurlAuthHeader::BasicEmptyUser(token),
            Some(&json),
        )?;
        let created: AdoPullRequestPayload = serde_json::from_str(&body).map_err(|err| {
            remote_err(
                "azure devops create pr",
                format!("failed to parse created Azure DevOps PR: {err}"),
            )
        })?;
        Ok(created.into_summary(owner, repo))
    }

    fn merge_pull_request(
        &self,
        token: &RedactedSecret,
        owner: &str,
        repo: &str,
        number: u64,
        method: PullRequestMergeMethod,
    ) -> CoreResult<()> {
        let (org, project) = split_ado_org_project(owner)?;
        let url = format!(
            "https://dev.azure.com/{org}/{project}/_apis/git/repositories/{repo}/pullrequests/{number}?api-version={AZURE_DEVOPS_API_VERSION}"
        );
        let merge_strategy = match method {
            PullRequestMergeMethod::Squash => "squash",
            PullRequestMergeMethod::Merge => "noFastForward",
            PullRequestMergeMethod::Rebase => "rebase",
        };
        let payload = AdoCompletePrBody {
            status: "completed",
            completion_options: AdoCompletionOptions { merge_strategy },
        };
        let json = serde_json::to_string(&payload).map_err(|err| {
            remote_err(
                "azure devops merge pr",
                format!("failed to serialize Azure DevOps completion body: {err}"),
            )
        })?;
        let _ = curl_https_json(
            "dev.azure.com",
            "PATCH",
            &url,
            CurlAuthHeader::BasicEmptyUser(token),
            Some(&json),
        )?;
        Ok(())
    }
}

/// Polymorphic factory returning the concrete `HostingProviderPort` adapter for `kind` (OCP/DIP).
#[must_use]
pub fn provider_for(kind: HostingProviderKind) -> Box<dyn HostingProviderPort> {
    match kind {
        HostingProviderKind::GitHub => Box::new(GitHubProvider::new()),
        HostingProviderKind::GitLab => Box::new(GitLabProvider::new()),
        HostingProviderKind::AzureDevOps => Box::new(AzureDevOpsProvider::new()),
    }
}

/// Fetches and checks out a Pull Request / Merge Request locally for any supported provider.
pub fn checkout_hosted_pr(
    repo_path: &Path,
    remote_name: &str,
    provider: HostingProviderKind,
    pr_number: u64,
) -> CoreResult<String> {
    if provider == HostingProviderKind::GitHub {
        return checkout_github_pr(repo_path, remote_name, pr_number);
    }

    let (refspec, local_branch) = match provider {
        HostingProviderKind::GitLab => (
            format!("merge-requests/{pr_number}/head:mr-{pr_number}"),
            format!("mr-{pr_number}"),
        ),
        HostingProviderKind::AzureDevOps => (
            format!("refs/pull/{pr_number}/merge:pr-{pr_number}"),
            format!("pr-{pr_number}"),
        ),
        HostingProviderKind::GitHub => unreachable!(),
    };

    let fetch_out = run_git(repo_path, &["fetch", remote_name, &refspec])?;
    if !fetch_out.status.success() {
        return Err(remote_err(
            "checkout pr",
            format!(
                "failed to fetch #{} from '{}': {}",
                pr_number,
                remote_name,
                extract_stderr(&fetch_out)
            ),
        ));
    }

    let checkout_out = run_git(repo_path, &["checkout", &local_branch])?;
    if !checkout_out.status.success() {
        return Err(CoreError::GitWriteFailed(format!(
            "failed to checkout '{}': {}",
            local_branch,
            extract_stderr(&checkout_out)
        )));
    }

    Ok(local_branch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_github_gitlab_and_azure_devops_remote_urls() {
        let gh = detect_hosted_repo("git@github.com:cflores/NiGiTo.git").expect("github");
        assert_eq!(gh.provider, HostingProviderKind::GitHub);
        assert_eq!(gh.owner, "cflores");
        assert_eq!(gh.repo, "NiGiTo");

        let gl_nested =
            detect_hosted_repo("https://gitlab.com/my-org/sub-team/nigito-ui.git").expect("gitlab");
        assert_eq!(gl_nested.provider, HostingProviderKind::GitLab);
        assert_eq!(gl_nested.owner, "my-org/sub-team");
        assert_eq!(gl_nested.repo, "nigito-ui");

        let gl_ssh = detect_hosted_repo("git@gitlab.com:team/core.git").expect("gitlab ssh");
        assert_eq!(gl_ssh.provider, HostingProviderKind::GitLab);
        assert_eq!(gl_ssh.owner, "team");
        assert_eq!(gl_ssh.repo, "core");

        let ado_https =
            detect_hosted_repo("https://acme@dev.azure.com/acme/Platform/_git/ShopCart")
                .expect("ado https");
        assert_eq!(ado_https.provider, HostingProviderKind::AzureDevOps);
        assert_eq!(ado_https.owner, "acme/Platform");
        assert_eq!(ado_https.repo, "ShopCart");

        let ado_ssh =
            detect_hosted_repo("git@ssh.dev.azure.com:v3/acme/Platform/ShopCart").expect("ado ssh");
        assert_eq!(ado_ssh.provider, HostingProviderKind::AzureDevOps);
        assert_eq!(ado_ssh.owner, "acme/Platform");
        assert_eq!(ado_ssh.repo, "ShopCart");

        assert!(detect_hosted_repo("/srv/local/repo.git").is_none());
    }

    #[test]
    fn encodes_base64_and_url_segments_correctly() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b":pat123"), "OnBhdDEyMw==");
        assert_eq!(
            url_encode_segment("my-org/sub-team/nigito"),
            "my-org%2Fsub-team%2Fnigito"
        );
    }

    #[test]
    fn deserializes_gitlab_mr_and_azure_devops_pr_payloads() {
        let gl_json = r#"{
            "iid": 17,
            "title": "Add GitLab provider",
            "description": "Zero-argv curl",
            "state": "opened",
            "draft": true,
            "source_branch": "feature/gitlab",
            "target_branch": "develop",
            "web_url": "https://gitlab.com/acme/nigito/-/merge_requests/17",
            "author": { "username": "cflores" }
        }"#;
        let gl_mr: GlMergeRequestPayload = serde_json::from_str(gl_json).expect("gl mr");
        let gl_summary = PullRequestSummary::from(gl_mr);
        assert_eq!(gl_summary.number, 17);
        assert!(gl_summary.is_draft);
        assert_eq!(gl_summary.state, PullRequestState::Open);
        assert_eq!(gl_summary.head_branch, "feature/gitlab");

        let ado_json = r#"{
            "pullRequestId": 91,
            "title": "Integrate Azure DevOps",
            "description": "Implements HostingProviderPort",
            "status": "active",
            "isDraft": false,
            "sourceRefName": "refs/heads/feature/ado",
            "targetRefName": "refs/heads/develop",
            "createdBy": { "displayName": "Carlos Flores" }
        }"#;
        let ado_pr: AdoPullRequestPayload = serde_json::from_str(ado_json).expect("ado pr");
        let ado_summary = ado_pr.into_summary("acme/Platform", "ShopCart");
        assert_eq!(ado_summary.number, 91);
        assert_eq!(ado_summary.head_branch, "feature/ado");
        assert_eq!(ado_summary.base_branch, "develop");
        assert_eq!(
            ado_summary.html_url,
            "https://dev.azure.com/acme/Platform/_git/ShopCart/pullrequest/91"
        );
    }
}
