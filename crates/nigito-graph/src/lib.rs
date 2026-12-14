#![forbid(unsafe_code)]

//! Incremental DAG lane & Bezier curve layout engine for large-scale repositories.
//! Zero UI dependencies so graph layout runs deterministically on background threads.

use nigito_core::{CommitOid, CommitSummary};
use serde::{Deserialize, Serialize};

/// Directed segment connecting a commit node to a parent lane across consecutive rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaneEdge {
    pub from_lane: usize,
    pub to_lane: usize,
    pub color_index: usize,
}

/// Compact GPU-ready layout row representing a single commit in a virtualized viewport.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphRow {
    pub row_index: usize,
    pub oid: CommitOid,
    pub lane: usize,
    pub color_index: usize,
    pub active_lanes: usize,
    pub outgoing_edges: Vec<LaneEdge>,
}

/// Incremental layout state updated page-by-page as commits stream in (Hito 2).
#[derive(Debug, Default)]
pub struct IncrementalGraphLayout {
    /// Expected parent OID per active lane slot (`None` means free lane ready for recycling).
    active_slots: Vec<Option<CommitOid>>,
    next_row_index: usize,
}

impl IncrementalGraphLayout {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a single commit in topological order and computes its lane and outgoing edges.
    /// Full octopus-merge & Bezier pass-through optimization will be expanded in Hito 2.
    pub fn push_commit(&mut self, commit: &CommitSummary) -> GraphRow {
        let lane = match self
            .active_slots
            .iter()
            .position(|slot| slot.as_ref() == Some(&commit.oid))
        {
            Some(existing) => existing,
            None => match self.active_slots.iter().position(Option::is_none) {
                Some(free) => free,
                None => {
                    self.active_slots.push(None);
                    self.active_slots.len() - 1
                }
            },
        };

        // Free any duplicate slots pointing to the same commit (merge convergence).
        for (idx, slot) in self.active_slots.iter_mut().enumerate() {
            if idx != lane && slot.as_ref() == Some(&commit.oid) {
                *slot = None;
            }
        }

        let mut outgoing_edges = Vec::with_capacity(commit.parents.len());

        if let Some(first_parent) = commit.parents.first() {
            self.active_slots[lane] = Some(first_parent.clone());
            outgoing_edges.push(LaneEdge {
                from_lane: lane,
                to_lane: lane,
                color_index: lane,
            });
        } else {
            self.active_slots[lane] = None;
        }

        for secondary_parent in commit.parents.iter().skip(1) {
            let target_lane = match self
                .active_slots
                .iter()
                .position(|slot| slot.as_ref() == Some(secondary_parent))
            {
                Some(existing) => existing,
                None => match self.active_slots.iter().position(Option::is_none) {
                    Some(free) => {
                        self.active_slots[free] = Some(secondary_parent.clone());
                        free
                    }
                    None => {
                        self.active_slots.push(Some(secondary_parent.clone()));
                        self.active_slots.len() - 1
                    }
                },
            };

            outgoing_edges.push(LaneEdge {
                from_lane: lane,
                to_lane: target_lane,
                color_index: target_lane,
            });
        }

        let row = GraphRow {
            row_index: self.next_row_index,
            oid: commit.oid.clone(),
            lane,
            color_index: lane,
            active_lanes: self.active_slots.len(),
            outgoing_edges,
        };
        self.next_row_index += 1;
        row
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nigito_core::Signature;

    fn oid(ch: char) -> CommitOid {
        CommitOid::new(ch.to_string().repeat(40)).expect("valid oid")
    }

    fn make_commit(id: char, parents: &[char]) -> CommitSummary {
        CommitSummary {
            oid: oid(id),
            parents: parents.iter().copied().map(oid).collect(),
            subject: format!("commit {id}"),
            body_preview: None,
            author: Signature {
                name: "Dev".to_string(),
                email: "dev@example.com".to_string(),
                timestamp_unix: 1_700_000_000,
            },
        }
    }

    #[test]
    fn linear_history_stays_on_single_lane() {
        let mut layout = IncrementalGraphLayout::new();
        let r0 = layout.push_commit(&make_commit('c', &['b']));
        let r1 = layout.push_commit(&make_commit('b', &['a']));
        let r2 = layout.push_commit(&make_commit('a', &[]));

        assert_eq!(r0.lane, 0);
        assert_eq!(r1.lane, 0);
        assert_eq!(r2.lane, 0);
        assert_eq!(r0.active_lanes, 1);
    }

    #[test]
    fn merge_commit_allocates_secondary_lane_and_converges() {
        let mut layout = IncrementalGraphLayout::new();
        let merge = layout.push_commit(&make_commit('d', &['c', 'b']));
        let main_c = layout.push_commit(&make_commit('c', &['a']));
        let feat_b = layout.push_commit(&make_commit('b', &['a']));
        let base_a = layout.push_commit(&make_commit('a', &[]));

        assert_eq!(merge.lane, 0);
        assert_eq!(merge.outgoing_edges.len(), 2);
        assert_eq!(merge.outgoing_edges[1].to_lane, 1);
        assert_eq!(main_c.lane, 0);
        assert_eq!(feat_b.lane, 1);
        assert_eq!(base_a.lane, 0);
    }
}
