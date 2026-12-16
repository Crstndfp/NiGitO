use std::collections::{BTreeMap, HashSet};

use nigito_core::{BranchRef, ChangedFile};

/// Flattened row rendered when the Staging panel is in `Tree` view mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileTreeRow {
    Folder {
        depth: usize,
        name: String,
    },
    File {
        depth: usize,
        file_name: String,
        entry: ChangedFile,
    },
}

#[derive(Default)]
struct DirNode {
    children: BTreeMap<String, DirNode>,
    files: Vec<(String, ChangedFile)>,
}

impl DirNode {
    fn insert(&mut self, components: &[String], file: ChangedFile) {
        if components.is_empty() {
            return;
        }
        if components.len() == 1 {
            self.files.push((components[0].clone(), file));
            return;
        }
        let child = self.children.entry(components[0].clone()).or_default();
        child.insert(&components[1..], file);
    }

    fn flatten(&self, depth: usize, out: &mut Vec<FileTreeRow>) {
        for (dir_name, child) in &self.children {
            out.push(FileTreeRow::Folder {
                depth,
                name: dir_name.clone(),
            });
            child.flatten(depth + 1, out);
        }
        for (file_name, entry) in &self.files {
            out.push(FileTreeRow::File {
                depth,
                file_name: file_name.clone(),
                entry: entry.clone(),
            });
        }
    }
}

/// Converts a flat list of changed files into a deterministic folder-grouped hierarchy
/// for the `Tree` toggle in the Staging panel.
#[must_use]
pub fn build_file_tree_rows(files: &[ChangedFile]) -> Vec<FileTreeRow> {
    let mut root = DirNode::default();
    for file in files {
        let components: Vec<String> = file
            .path
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        root.insert(&components, file.clone());
    }

    let mut rows = Vec::with_capacity(files.len() * 2);
    root.flatten(0, &mut rows);
    rows
}

/// Flattened row rendered when grouping branches by `/` directory prefixes (`feature/`, `origin/feature/`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BranchTreeRow {
    Folder {
        depth: usize,
        folder_key: String,
        name: String,
        branch_count: usize,
        expanded: bool,
    },
    Branch {
        depth: usize,
        leaf_name: String,
        branch: BranchRef,
    },
}

#[derive(Default)]
struct BranchDirNode {
    children: BTreeMap<String, BranchDirNode>,
    branches: Vec<(String, BranchRef)>,
}

impl BranchDirNode {
    fn insert(&mut self, segments: &[&str], branch: BranchRef) {
        if segments.is_empty() {
            return;
        }
        if segments.len() == 1 {
            self.branches.push((segments[0].to_string(), branch));
            return;
        }
        let child = self.children.entry(segments[0].to_string()).or_default();
        child.insert(&segments[1..], branch);
    }

    fn count_branches(&self) -> usize {
        self.branches.len()
            + self
                .children
                .values()
                .map(Self::count_branches)
                .sum::<usize>()
    }

    fn flatten(
        &self,
        depth: usize,
        prefix: &str,
        collapsed: &HashSet<String>,
        out: &mut Vec<BranchTreeRow>,
    ) {
        // Emit direct leaf branches first (e.g. `develop`, `main`), then grouped folders (`feature/`, `fix/`).
        for (leaf_name, branch) in &self.branches {
            out.push(BranchTreeRow::Branch {
                depth,
                leaf_name: leaf_name.clone(),
                branch: branch.clone(),
            });
        }
        for (folder_name, child) in &self.children {
            let folder_key = if prefix.is_empty() {
                folder_name.clone()
            } else {
                format!("{prefix}/{folder_name}")
            };
            let expanded = !collapsed.contains(&folder_key);
            out.push(BranchTreeRow::Folder {
                depth,
                folder_key: folder_key.clone(),
                name: folder_name.clone(),
                branch_count: child.count_branches(),
                expanded,
            });
            if expanded {
                child.flatten(depth + 1, &folder_key, collapsed, out);
            }
        }
    }
}

/// Groups a slice of `BranchRef`s by `/` directory prefixes into collapsible folder rows.
#[must_use]
pub fn build_branch_tree_rows(
    scope_prefix: &str,
    branches: &[&BranchRef],
    collapsed_folders: &HashSet<String>,
) -> Vec<BranchTreeRow> {
    let mut root = BranchDirNode::default();
    for branch in branches {
        let segments: Vec<&str> = branch.name.split('/').filter(|s| !s.is_empty()).collect();
        if segments.is_empty() {
            root.insert(&[branch.name.as_str()], (*branch).clone());
        } else {
            root.insert(&segments, (*branch).clone());
        }
    }

    let mut rows = Vec::with_capacity(branches.len() * 2);
    root.flatten(0, scope_prefix, collapsed_folders, &mut rows);
    rows
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use nigito_core::FileChangeStatus;

    use super::*;

    fn file(path: &str) -> ChangedFile {
        ChangedFile {
            path: PathBuf::from(path),
            old_path: None,
            status: FileChangeStatus::Modified,
            is_binary: false,
        }
    }

    #[test]
    fn groups_nested_paths_into_sorted_folder_hierarchy() {
        let files = vec![
            file("README.md"),
            file("crates/nigito-ui/src/shell.rs"),
            file("crates/nigito-ui/src/diff_view.rs"),
        ];
        let rows = build_file_tree_rows(&files);

        assert!(matches!(&rows[0], FileTreeRow::Folder { depth: 0, name } if name == "crates"));
        assert!(matches!(&rows[1], FileTreeRow::Folder { depth: 1, name } if name == "nigito-ui"));
        assert!(matches!(&rows[2], FileTreeRow::Folder { depth: 2, name } if name == "src"));
        assert!(matches!(&rows[3], FileTreeRow::File { depth: 3, file_name, .. } if file_name == "shell.rs"));
        assert!(matches!(&rows[4], FileTreeRow::File { depth: 3, file_name, .. } if file_name == "diff_view.rs"));
        assert!(matches!(&rows[5], FileTreeRow::File { depth: 0, file_name, .. } if file_name == "README.md"));
    }

    #[test]
    fn groups_branches_into_collapsible_folders() {
        use nigito_core::{CommitOid, RefScope};
        let oid = CommitOid::new("a".repeat(40)).expect("oid");
        let b1 = BranchRef {
            name: "develop".to_string(),
            full_name: "refs/heads/develop".to_string(),
            scope: RefScope::Local,
            target: oid.clone(),
            is_head: true,
            upstream: None,
            ahead: 0,
            behind: 0,
        };
        let b2 = BranchRef {
            name: "feature/auth-jwt".to_string(),
            full_name: "refs/heads/feature/auth-jwt".to_string(),
            scope: RefScope::Local,
            target: oid.clone(),
            is_head: false,
            upstream: None,
            ahead: 0,
            behind: 0,
        };
        let b3 = BranchRef {
            name: "feature/catalog".to_string(),
            full_name: "refs/heads/feature/catalog".to_string(),
            scope: RefScope::Local,
            target: oid,
            is_head: false,
            upstream: None,
            ahead: 0,
            behind: 0,
        };
        let refs = vec![&b1, &b2, &b3];

        let expanded = build_branch_tree_rows("local", &refs, &HashSet::new());
        assert_eq!(expanded.len(), 4);
        assert!(matches!(&expanded[0], BranchTreeRow::Branch { depth: 0, leaf_name, .. } if leaf_name == "develop"));
        assert!(matches!(&expanded[1], BranchTreeRow::Folder { depth: 0, name, branch_count: 2, expanded: true, .. } if name == "feature"));
        assert!(matches!(&expanded[2], BranchTreeRow::Branch { depth: 1, leaf_name, .. } if leaf_name == "auth-jwt"));

        let mut collapsed = HashSet::new();
        collapsed.insert("local/feature".to_string());
        let collapsed_rows = build_branch_tree_rows("local", &refs, &collapsed);
        assert_eq!(collapsed_rows.len(), 2);
        assert!(matches!(&collapsed_rows[1], BranchTreeRow::Folder { expanded: false, .. }));
    }
}
