use std::collections::BTreeMap;

use nigito_core::ChangedFile;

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
}
