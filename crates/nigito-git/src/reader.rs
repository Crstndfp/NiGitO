use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Command;

use gix::bstr::ByteSlice;
use gix::revision::walk::Sorting;
use nigito_core::{
    BranchRef, ChangedFile, CommitOid, CommitPage, CommitPageRequest, CommitSummary, CoreError,
    CoreResult, FileDiff, GitReadPort, RefScope, RemoteInfo, RemoteTransport, RepositoryTab,
    Signature, StashEntry, WorktreeStatus,
};
use nigito_security::redact_url_credentials;

use crate::validate_local_git_repository;

/// 4 MB in-memory packfile object cache to accelerate commit-graph and revwalk lookups on large repos.
const OBJECT_CACHE_BYTES: usize = 4 * 1024 * 1024;

/// Pure-Rust high-performance Git reader backed by `gitoxide` (`gix`).
/// Uses `.git/objects/info/commit-graph` and parallel packfile access when available.
#[derive(Debug, Default, Clone, Copy)]
pub struct GixGitReader;

impl GixGitReader {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    fn open_repo(repo_path: &Path) -> CoreResult<gix::Repository> {
        let mut repo = gix::open(repo_path).map_err(|err| {
            CoreError::GitReadFailed(format!("failed to open '{}': {err}", repo_path.display()))
        })?;
        repo.object_cache_size_if_unset(OBJECT_CACHE_BYTES);
        Ok(repo)
    }

    fn parse_oid(id: gix::ObjectId) -> CoreResult<CommitOid> {
        CommitOid::new(id.to_hex().to_string())
            .map_err(|err| CoreError::GitReadFailed(format!("invalid object id: {err}")))
    }

    fn read_branch_tracking(repo_path: &Path) -> HashMap<String, (Option<String>, u32, u32)> {
        let output = Command::new("git")
            .arg("-C")
            .arg(repo_path)
            .args([
                "for-each-ref",
                "--format=%(refname:short)%09%(upstream:short)%09%(upstream:track,nobracket)",
                "refs/heads",
            ])
            .env("GIT_TERMINAL_PROMPT", "0")
            .output();
        match output {
            Ok(out) if out.status.success() => {
                parse_for_each_ref_tracking(&String::from_utf8_lossy(&out.stdout))
            }
            _ => HashMap::new(),
        }
    }

    fn split_commit_message(raw: &[u8]) -> (String, Option<String>) {
        let decoded = raw.to_str_lossy();
        let mut lines = decoded.lines();
        let subject = lines
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("(no commit message)")
            .to_string();

        let body_joined: String = lines
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ");

        let body_preview = if body_joined.is_empty() {
            None
        } else if body_joined.chars().count() > 140 {
            let truncated: String = body_joined.chars().take(137).collect();
            Some(format!("{truncated}..."))
        } else {
            Some(body_joined)
        };

        (subject, body_preview)
    }

    fn collect_walk_tips(repo: &gix::Repository) -> Vec<gix::ObjectId> {
        let mut seen = HashSet::new();
        let mut tips = Vec::new();

        if let Ok(mut head) = repo.head()
            && let Ok(head_commit) = head.peel_to_commit()
            && seen.insert(head_commit.id)
        {
            tips.push(head_commit.id);
        }

        if let Ok(refs) = repo.references()
            && let Ok(iter) = refs.all()
        {
            for mut reference in iter.flatten() {
                let full_name = reference.name().as_bstr().to_str_lossy();
                let is_branch_or_tag = full_name.starts_with("refs/heads/")
                    || full_name.starts_with("refs/remotes/")
                    || full_name.starts_with("refs/tags/");
                if !is_branch_or_tag || full_name.ends_with("/HEAD") {
                    continue;
                }
                if let Ok(peeled) = reference.peel_to_id()
                    && let Ok(obj) = peeled.object()
                    && obj.kind == gix::object::Kind::Commit
                    && seen.insert(obj.id)
                {
                    tips.push(obj.id);
                }
            }
        }

        tips
    }
}

impl GitReadPort for GixGitReader {
    fn inspect_repository(&self, repo_path: &Path) -> CoreResult<RepositoryTab> {
        validate_local_git_repository(repo_path)
    }

    fn list_refs(&self, repo_path: &Path) -> CoreResult<Vec<BranchRef>> {
        let repo = Self::open_repo(repo_path)?;
        let head_ref_name: Option<String> = repo
            .head()
            .ok()
            .and_then(|head| head.referent_name().map(|n| n.as_bstr().to_str_lossy().into_owned()));

        let refs = repo
            .references()
            .map_err(|err| CoreError::GitReadFailed(format!("failed to read references: {err}")))?;
        let iter = refs
            .all()
            .map_err(|err| CoreError::GitReadFailed(format!("failed to iterate references: {err}")))?;

        let tracking = Self::read_branch_tracking(repo_path);
        let mut results = Vec::new();

        for mut reference in iter.flatten() {
            let full_name = reference.name().as_bstr().to_str_lossy().into_owned();
            if full_name.ends_with("/HEAD") {
                continue;
            }

            let (scope, short_name) = if let Some(name) = full_name.strip_prefix("refs/heads/") {
                (RefScope::Local, name.to_string())
            } else if let Some(name) = full_name.strip_prefix("refs/remotes/") {
                (RefScope::Remote, name.to_string())
            } else if let Some(name) = full_name.strip_prefix("refs/tags/") {
                (RefScope::Tag, name.to_string())
            } else {
                continue;
            };

            let Ok(peeled) = reference.peel_to_id() else {
                continue;
            };
            let Ok(obj) = peeled.object() else {
                continue;
            };
            if obj.kind != gix::object::Kind::Commit {
                continue;
            }
            let Ok(target) = Self::parse_oid(obj.id) else {
                continue;
            };

            let is_head = head_ref_name.as_deref() == Some(full_name.as_str());
            let (upstream, ahead, behind) = if scope == RefScope::Local {
                tracking
                    .get(&short_name)
                    .cloned()
                    .unwrap_or((None, 0, 0))
            } else {
                (None, 0, 0)
            };
            results.push(BranchRef {
                name: short_name,
                full_name,
                scope,
                target,
                is_head,
                upstream,
                ahead,
                behind,
            });
        }

        // Deterministic sort: HEAD branch first, then Local -> Remote -> Tag, then alphabetical.
        results.sort_by(|a, b| {
            let scope_rank = |s: RefScope| match s {
                RefScope::Local => 0,
                RefScope::Remote => 1,
                RefScope::Tag => 2,
            };
            b.is_head
                .cmp(&a.is_head)
                .then_with(|| scope_rank(a.scope).cmp(&scope_rank(b.scope)))
                .then_with(|| a.name.cmp(&b.name))
        });

        Ok(results)
    }

    fn list_remotes(&self, repo_path: &Path) -> CoreResult<Vec<RemoteInfo>> {
        let repo = Self::open_repo(repo_path)?;
        let mut remotes = Vec::new();

        for name_cow in repo.remote_names() {
            let name = name_cow.to_str_lossy().into_owned();
            let Ok(remote) = repo.find_remote(&*name_cow) else {
                continue;
            };

            let raw_fetch = remote
                .url(gix::remote::Direction::Fetch)
                .map(|u| u.to_bstring().to_str_lossy().into_owned())
                .unwrap_or_default();
            let raw_push = remote
                .url(gix::remote::Direction::Push)
                .map(|u| u.to_bstring().to_str_lossy().into_owned());

            let transport = RemoteTransport::detect(&raw_fetch);
            let fetch_url = redact_url_credentials(&raw_fetch);
            let push_url = raw_push.map(|u| redact_url_credentials(&u));

            remotes.push(RemoteInfo {
                name,
                fetch_url,
                push_url,
                transport,
                health_warning: None,
            });
        }

        Ok(remotes)
    }

    fn read_commit_page(
        &self,
        repo_path: &Path,
        request: &CommitPageRequest,
    ) -> CoreResult<CommitPage> {
        let repo = Self::open_repo(repo_path)?;
        let tips = Self::collect_walk_tips(&repo);
        if tips.is_empty() {
            return Ok(CommitPage {
                commits: Vec::new(),
                has_more: false,
            });
        }

        let walk = repo
            .rev_walk(tips)
            .sorting(Sorting::DateOrder)
            .use_commit_graph(true)
            .all()
            .map_err(|err| CoreError::GitReadFailed(format!("revwalk failed: {err}")))?;

        let filter_lower = request
            .filter_query
            .as_deref()
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(str::to_ascii_lowercase);

        let limit = request.limit.max(1);
        let mut matched_count = 0usize;
        let mut commits = Vec::with_capacity(limit.min(2_000));
        let mut has_more = false;

        for item in walk {
            let info = match item {
                Ok(info) => info,
                Err(err) => {
                    return Err(CoreError::GitReadFailed(format!(
                        "revwalk entry error: {err}"
                    )));
                }
            };

            let commit = info.object().map_err(|err| {
                CoreError::GitReadFailed(format!("failed to read commit object: {err}"))
            })?;

            let oid = Self::parse_oid(commit.id)?;
            let (subject, body_preview) = Self::split_commit_message(commit.message_raw_sloppy());

            let author_sig = commit.author().ok();
            let author_name = author_sig
                .as_ref()
                .map(|a| a.name.to_str_lossy().into_owned())
                .unwrap_or_else(|| "Unknown".to_string());
            let author_email = author_sig
                .as_ref()
                .map(|a| a.email.to_str_lossy().into_owned())
                .unwrap_or_default();
            let timestamp_unix = author_sig
                .as_ref()
                .and_then(|a| a.time().ok())
                .map(|t| t.seconds)
                .unwrap_or(0);

            if let Some(ref query) = filter_lower {
                let matches = subject.to_ascii_lowercase().contains(query)
                    || author_name.to_ascii_lowercase().contains(query)
                    || oid.as_str().starts_with(query);
                if !matches {
                    continue;
                }
            }

            if matched_count < request.offset {
                matched_count += 1;
                continue;
            }

            if commits.len() >= limit {
                has_more = true;
                break;
            }

            let mut parents = Vec::new();
            for parent_id in commit.parent_ids() {
                if let Ok(parsed) = Self::parse_oid(parent_id.detach()) {
                    parents.push(parsed);
                }
            }

            commits.push(CommitSummary {
                oid,
                parents,
                subject,
                body_preview,
                author: Signature {
                    name: author_name,
                    email: author_email,
                    timestamp_unix,
                },
            });
            matched_count += 1;
        }

        Ok(CommitPage { commits, has_more })
    }

    fn read_worktree_status(&self, repo_path: &Path) -> CoreResult<WorktreeStatus> {
        crate::diff::read_worktree_status_porcelain(repo_path)
    }

    fn read_file_inline_diff(
        &self,
        repo_path: &Path,
        file_path: &Path,
        staged: bool,
    ) -> CoreResult<FileDiff> {
        crate::diff::read_inline_diff(repo_path, file_path, staged)
    }

    fn read_commit_files(&self, repo_path: &Path, oid: &CommitOid) -> CoreResult<Vec<ChangedFile>> {
        crate::diff::read_commit_changed_files(repo_path, oid)
    }

    fn read_commit_file_diff(
        &self,
        repo_path: &Path,
        oid: &CommitOid,
        file_path: &Path,
    ) -> CoreResult<FileDiff> {
        crate::diff::read_commit_file_inline_diff(repo_path, oid, file_path)
    }

    fn list_stashes(&self, repo_path: &Path) -> CoreResult<Vec<StashEntry>> {
        crate::stash::read_stash_entries(repo_path)
    }
}

fn parse_for_each_ref_tracking(raw: &str) -> HashMap<String, (Option<String>, u32, u32)> {
    let mut map = HashMap::new();
    for line in raw.lines() {
        let mut parts = line.split('\t');
        let Some(branch) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let upstream = parts
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let track = parts.next().map(str::trim).unwrap_or("");

        let mut ahead = 0u32;
        let mut behind = 0u32;
        for segment in track.split(',') {
            let seg = segment.trim();
            if let Some(n) = seg.strip_prefix("ahead ") {
                ahead = n.trim().parse().unwrap_or(0);
            } else if let Some(n) = seg.strip_prefix("behind ") {
                behind = n.trim().parse().unwrap_or(0);
            }
        }
        map.insert(branch.to_string(), (upstream, ahead, behind));
    }
    map
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    fn create_temp_git_repo(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("nigito-gix-test-{tag}-{nanos}"));
        std::fs::create_dir_all(&dir).expect("create temp repo dir");

        let run = |args: &[&str]| {
            let status = Command::new("git")
                .current_dir(&dir)
                .args(args)
                .env("GIT_AUTHOR_NAME", "NiGiTo Tester")
                .env("GIT_AUTHOR_EMAIL", "test@nigito.dev")
                .env("GIT_COMMITTER_NAME", "NiGiTo Tester")
                .env("GIT_COMMITTER_EMAIL", "test@nigito.dev")
                .status()
                .expect("spawn git");
            assert!(status.success(), "git {args:?} failed");
        };

        run(&["init", "-b", "develop"]);
        std::fs::write(dir.join("README.md"), "# Test\n").unwrap();
        run(&["add", "README.md"]);
        run(&["commit", "-m", "chore: initial commit"]);

        run(&["checkout", "-b", "feature/dag"]);
        std::fs::write(dir.join("dag.txt"), "lane 1\n").unwrap();
        run(&["add", "dag.txt"]);
        run(&["commit", "-m", "feat: add dag layout\n\nDetailed commit body line."]);

        run(&["checkout", "develop"]);
        std::fs::write(dir.join("main.txt"), "lane 0\n").unwrap();
        run(&["add", "main.txt"]);
        run(&["commit", "-m", "feat: update develop"]);
        run(&["merge", "--no-ff", "feature/dag", "-m", "Merge feature/dag into develop"]);

        dir
    }

    #[test]
    fn reads_refs_and_paginated_commits_with_gix() {
        let repo_dir = create_temp_git_repo("paginated");
        let reader = GixGitReader::new();

        let refs = reader.list_refs(&repo_dir).expect("list refs");
        assert!(refs.iter().any(|r| r.name == "develop" && r.is_head && r.scope == RefScope::Local));
        assert!(refs.iter().any(|r| r.name == "feature/dag" && !r.is_head));

        let page1 = reader
            .read_commit_page(
                &repo_dir,
                &CommitPageRequest {
                    offset: 0,
                    limit: 2,
                    filter_query: None,
                },
            )
            .expect("page 1");
        assert_eq!(page1.commits.len(), 2);
        assert!(page1.has_more);
        assert_eq!(page1.commits[0].parents.len(), 2); // merge commit first

        let page2 = reader
            .read_commit_page(
                &repo_dir,
                &CommitPageRequest {
                    offset: 2,
                    limit: 5,
                    filter_query: None,
                },
            )
            .expect("page 2");
        assert_eq!(page2.commits.len(), 2);
        assert!(!page2.has_more);

        let filtered = reader
            .read_commit_page(
                &repo_dir,
                &CommitPageRequest {
                    offset: 0,
                    limit: 10,
                    filter_query: Some("dag layout".to_string()),
                },
            )
            .expect("filtered");
        assert_eq!(filtered.commits.len(), 1);
        assert_eq!(
            filtered.commits[0].body_preview.as_deref(),
            Some("Detailed commit body line.")
        );

        let _ = std::fs::remove_dir_all(&repo_dir);
    }

    #[test]
    fn parses_for_each_ref_ahead_behind_tracking() {
        let sample = "\
develop\torigin/develop\tahead 2, behind 5
main\torigin/main\tbehind 3
feature/ui\torigin/feature/ui\tahead 4
feature/gone\torigin/feature/gone\tgone
feature/local\t\t
";
        let map = parse_for_each_ref_tracking(sample);
        assert_eq!(
            map.get("develop"),
            Some(&(Some("origin/develop".to_string()), 2, 5))
        );
        assert_eq!(
            map.get("main"),
            Some(&(Some("origin/main".to_string()), 0, 3))
        );
        assert_eq!(
            map.get("feature/ui"),
            Some(&(Some("origin/feature/ui".to_string()), 4, 0))
        );
        assert_eq!(
            map.get("feature/gone"),
            Some(&(Some("origin/feature/gone".to_string()), 0, 0))
        );
        assert_eq!(map.get("feature/local"), Some(&(None, 0, 0)));
    }
}
