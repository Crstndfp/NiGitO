use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::model::CommitOid;

/// Classifies an action recorded in the per-tab Undo/Redo ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum UndoActionKind {
    Commit,
    AmendCommit,
    CheckoutBranch {
        from_branch: String,
        to_branch: String,
    },
    StashPush {
        stash_message: String,
    },
    StashPop {
        stash_message: String,
    },
    LocalReset,
    /// Merge, Rebase, Cherry-Pick, or Revert head transition restored cleanly via `git reset --keep`.
    HistoryMutation {
        operation: String,
    },
    CreateTag {
        tag_name: String,
        target: CommitOid,
    },
    /// Irreversible shared-history action (e.g., `git push`) acting as a safety barrier.
    RemoteSafetyBarrier {
        operation: String,
    },
}

/// Snapshot entry representing a single reversible state transition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoEntry {
    pub description: String,
    pub kind: UndoActionKind,
    pub before_head: Option<CommitOid>,
    pub after_head: Option<CommitOid>,
}

/// Result returned when applying an undo or redo transition from the ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoOutcome {
    pub entry: UndoEntry,
    pub target_head: Option<CommitOid>,
}

/// Deterministic in-memory Undo/Redo stack backed by Git `reflog` OIDs.
/// Enforces remote safety barriers so local Undo never silently rewrites pushed history.
#[derive(Debug, Default, Clone)]
pub struct UndoLedger {
    undo_stack: Vec<UndoEntry>,
    redo_stack: Vec<UndoEntry>,
    max_entries: usize,
}

impl UndoLedger {
    pub const DEFAULT_CAPACITY: usize = 64;

    #[must_use]
    pub fn new(max_entries: usize) -> Self {
        Self {
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            max_entries: max_entries.max(1),
        }
    }

    /// Records a new action and invalidates any previously undone redo branch.
    pub fn record(&mut self, entry: UndoEntry) {
        self.redo_stack.clear();
        if self.undo_stack.len() >= self.max_entries {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(entry);
    }

    /// Inserts a safety barrier after remote mutations (`push`, etc.).
    pub fn record_remote_barrier(&mut self, operation: impl Into<String>, current_head: Option<CommitOid>) {
        let op = operation.into();
        self.record(UndoEntry {
            description: format!("Remote barrier: {op}"),
            kind: UndoActionKind::RemoteSafetyBarrier { operation: op },
            before_head: current_head.clone(),
            after_head: current_head,
        });
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        matches!(
            self.undo_stack.last(),
            Some(entry) if !matches!(entry.kind, UndoActionKind::RemoteSafetyBarrier { .. })
        )
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Pops the latest reversible local entry for Undo, refusing to cross a remote safety barrier.
    pub fn pop_undo(&mut self) -> CoreResult<UndoOutcome> {
        let Some(top) = self.undo_stack.last() else {
            return Err(CoreError::UndoStackEmpty("undo"));
        };

        if let UndoActionKind::RemoteSafetyBarrier { operation } = &top.kind {
            return Err(CoreError::UndoBarrierReached(format!(
                "cannot undo past remote operation '{operation}'"
            )));
        }

        let entry = self.undo_stack.pop().expect("checked non-empty");
        let target_head = entry.before_head.clone();
        self.redo_stack.push(entry.clone());
        Ok(UndoOutcome { entry, target_head })
    }

    /// Pops the latest undone entry for Redo.
    pub fn pop_redo(&mut self) -> CoreResult<UndoOutcome> {
        let Some(entry) = self.redo_stack.pop() else {
            return Err(CoreError::UndoStackEmpty("redo"));
        };
        let target_head = entry.after_head.clone();
        self.undo_stack.push(entry.clone());
        Ok(UndoOutcome { entry, target_head })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oid(ch: char) -> CommitOid {
        CommitOid::new(ch.to_string().repeat(40)).expect("valid test oid")
    }

    #[test]
    fn undo_and_redo_preserve_before_and_after_heads() {
        let mut ledger = UndoLedger::new(10);
        let head_1 = oid('1');
        let head_2 = oid('2');

        ledger.record(UndoEntry {
            description: "Commit feature".to_string(),
            kind: UndoActionKind::Commit,
            before_head: Some(head_1.clone()),
            after_head: Some(head_2.clone()),
        });

        assert!(ledger.can_undo());
        assert!(!ledger.can_redo());

        let undone = ledger.pop_undo().expect("undo succeeds");
        assert_eq!(undone.target_head, Some(head_1));
        assert!(!ledger.can_undo());
        assert!(ledger.can_redo());

        let redone = ledger.pop_redo().expect("redo succeeds");
        assert_eq!(redone.target_head, Some(head_2));
        assert!(ledger.can_undo());
    }

    #[test]
    fn remote_barrier_blocks_local_undo() {
        let mut ledger = UndoLedger::new(10);
        let head = oid('a');

        ledger.record(UndoEntry {
            description: "Commit local".to_string(),
            kind: UndoActionKind::Commit,
            before_head: Some(oid('9')),
            after_head: Some(head.clone()),
        });
        ledger.record_remote_barrier("push origin/develop", Some(head));

        assert!(!ledger.can_undo());
        let err = ledger.pop_undo().expect_err("barrier must reject undo");
        assert!(matches!(err, CoreError::UndoBarrierReached(_)));
    }
}
