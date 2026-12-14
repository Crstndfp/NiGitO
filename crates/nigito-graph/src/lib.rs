#![forbid(unsafe_code)]

//! Deterministic incremental DAG lane & Bezier curve layout engine for large-scale repositories.
//! Zero UI dependencies so graph layout runs cleanly on background worker threads and is 100% unit-testable.

use nigito_core::{CommitOid, CommitSummary};
use serde::{Deserialize, Serialize};

/// Directed segment spanning half a row height (either top `0 -> H/2` or bottom `H/2 -> H`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaneEdge {
    pub from_lane: usize,
    pub to_lane: usize,
    pub color_index: usize,
}

/// Uninterrupted vertical rail passing through a row (`0 -> H`) for an active parallel branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassThroughLane {
    pub lane: usize,
    pub color_index: usize,
}

/// Compact GPU-ready layout row representing a single commit in a virtualized viewport.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphRow {
    pub row_index: usize,
    pub oid: CommitOid,
    pub lane: usize,
    pub color_index: usize,
    pub is_merge: bool,
    pub active_lanes: usize,
    /// Pass-through vertical lines for branches unaffected by this commit.
    pub pass_through_lanes: Vec<PassThroughLane>,
    /// Top-half segments flowing from row `r - 1` into `(lane, H/2)`.
    pub incoming_edges: Vec<LaneEdge>,
    /// Bottom-half segments flowing from `(lane, H/2)` toward parent lanes in row `r + 1`.
    pub outgoing_edges: Vec<LaneEdge>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ActiveSlot {
    target: CommitOid,
    color_index: usize,
}

/// Incremental layout state updated page-by-page as commits stream in from `GitReadPort`.
/// Guarantees identical output whether fed in one batch or streamed across 1,000-commit pages.
#[derive(Debug, Default, Clone)]
pub struct IncrementalGraphLayout {
    active_slots: Vec<Option<ActiveSlot>>,
    next_row_index: usize,
    next_color: usize,
    max_lanes: usize,
}

impl IncrementalGraphLayout {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Maximum number of concurrent lanes observed across all processed rows.
    #[must_use]
    pub fn max_lanes(&self) -> usize {
        self.max_lanes
    }

    /// Total number of rows processed so far.
    #[must_use]
    pub fn len(&self) -> usize {
        self.next_row_index
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.next_row_index == 0
    }

    fn alloc_color(&mut self) -> usize {
        let color = self.next_color;
        self.next_color = self.next_color.wrapping_add(1);
        color
    }

    fn find_or_alloc_free_slot(&mut self, slot: ActiveSlot) -> usize {
        if let Some(free) = self.active_slots.iter().position(Option::is_none) {
            self.active_slots[free] = Some(slot);
            free
        } else {
            self.active_slots.push(Some(slot));
            self.active_slots.len() - 1
        }
    }

    fn trim_trailing_empty_slots(&mut self) {
        while matches!(self.active_slots.last(), Some(None)) {
            self.active_slots.pop();
        }
    }

    /// Appends a page of commits in topological/date order and returns their computed `GraphRow`s.
    pub fn push_batch(&mut self, commits: &[CommitSummary]) -> Vec<GraphRow> {
        let mut rows = Vec::with_capacity(commits.len());
        for commit in commits {
            rows.push(self.push_commit(commit));
        }
        rows
    }

    /// Appends a single commit and computes its lane, pass-through rails, incoming, and outgoing edges.
    pub fn push_commit(&mut self, commit: &CommitSummary) -> GraphRow {
        // 1. Locate primary lane expecting this commit (or allocate a fresh lane for a new branch tip).
        let (lane, color_index) = match self
            .active_slots
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|s| s.target == commit.oid))
        {
            Some(existing) => {
                let color = self.active_slots[existing]
                    .as_ref()
                    .expect("matched Some")
                    .color_index;
                (existing, color)
            }
            None => {
                let color = self.alloc_color();
                let allocated = if let Some(free) = self.active_slots.iter().position(Option::is_none)
                {
                    free
                } else {
                    self.active_slots.push(None);
                    self.active_slots.len() - 1
                };
                (allocated, color)
            }
        };

        // 2. Partition existing active slots into incoming edges (converging on this commit)
        //    vs pass-through rails (continuing uninterrupted down the row).
        let mut incoming_edges = Vec::new();
        let mut pass_through_lanes = Vec::new();
        let mut duplicate_lanes_to_clear = Vec::new();

        for (col, slot_opt) in self.active_slots.iter().enumerate() {
            if let Some(slot) = slot_opt {
                if slot.target == commit.oid {
                    incoming_edges.push(LaneEdge {
                        from_lane: col,
                        to_lane: lane,
                        color_index: slot.color_index,
                    });
                    if col != lane {
                        duplicate_lanes_to_clear.push(col);
                    }
                } else if col != lane {
                    pass_through_lanes.push(PassThroughLane {
                        lane: col,
                        color_index: slot.color_index,
                    });
                }
            }
        }

        for col in duplicate_lanes_to_clear {
            self.active_slots[col] = None;
        }

        // 3. Assign parent targets for the bottom half (`H/2 -> H`).
        let mut outgoing_edges = Vec::with_capacity(commit.parents.len());
        let mut max_edge_lane = lane;

        if let Some(first_parent) = commit.parents.first() {
            // If another lane is already tracking `first_parent`, curve into it and free `lane`.
            let existing_other = self.active_slots.iter().enumerate().position(|(idx, slot)| {
                idx != lane && slot.as_ref().is_some_and(|s| &s.target == first_parent)
            });

            if let Some(target_lane) = existing_other {
                self.active_slots[lane] = None;
                outgoing_edges.push(LaneEdge {
                    from_lane: lane,
                    to_lane: target_lane,
                    color_index,
                });
                max_edge_lane = max_edge_lane.max(target_lane);
            } else {
                self.active_slots[lane] = Some(ActiveSlot {
                    target: first_parent.clone(),
                    color_index,
                });
                outgoing_edges.push(LaneEdge {
                    from_lane: lane,
                    to_lane: lane,
                    color_index,
                });
            }
        } else {
            // Root commit: terminates this branch lane.
            self.active_slots[lane] = None;
        }

        // Secondary parents (merges & octopus merges).
        for secondary_parent in commit.parents.iter().skip(1) {
            let existing_lane = self
                .active_slots
                .iter()
                .position(|slot| slot.as_ref().is_some_and(|s| &s.target == secondary_parent));

            let (target_lane, edge_color) = if let Some(existing) = existing_lane {
                let existing_color = self.active_slots[existing]
                    .as_ref()
                    .expect("matched Some")
                    .color_index;
                (existing, existing_color)
            } else {
                let branch_color = self.alloc_color();
                let allocated = self.find_or_alloc_free_slot(ActiveSlot {
                    target: secondary_parent.clone(),
                    color_index: branch_color,
                });
                (allocated, branch_color)
            };

            outgoing_edges.push(LaneEdge {
                from_lane: lane,
                to_lane: target_lane,
                color_index: edge_color,
            });
            max_edge_lane = max_edge_lane.max(target_lane);
        }

        // Capture lane span before trimming so this row knows its full visual width.
        let incoming_max = incoming_edges
            .iter()
            .map(|e| e.from_lane.max(e.to_lane))
            .max()
            .unwrap_or(0);
        let pass_max = pass_through_lanes.iter().map(|p| p.lane).max().unwrap_or(0);
        let active_lanes = (lane
            .max(max_edge_lane)
            .max(incoming_max)
            .max(pass_max)
            + 1)
        .max(self.active_slots.len());

        self.trim_trailing_empty_slots();
        self.max_lanes = self.max_lanes.max(active_lanes);

        let row = GraphRow {
            row_index: self.next_row_index,
            oid: commit.oid.clone(),
            lane,
            color_index,
            is_merge: commit.parents.len() > 1,
            active_lanes,
            pass_through_lanes,
            incoming_edges,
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

    fn oid_from_num(n: u64) -> CommitOid {
        CommitOid::new(format!("{n:040x}")).expect("valid hex oid")
    }

    fn make_commit(id: u64, parents: &[u64]) -> CommitSummary {
        CommitSummary {
            oid: oid_from_num(id),
            parents: parents.iter().copied().map(oid_from_num).collect(),
            subject: format!("commit #{id}"),
            body_preview: None,
            author: Signature {
                name: "Dev".to_string(),
                email: "dev@example.com".to_string(),
                timestamp_unix: 1_700_000_000 + id as i64,
            },
        }
    }

    #[test]
    fn linear_history_stays_on_single_lane_with_persistent_color() {
        let mut layout = IncrementalGraphLayout::new();
        let rows = layout.push_batch(&[
            make_commit(3, &[2]),
            make_commit(2, &[1]),
            make_commit(1, &[]),
        ]);

        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|r| r.lane == 0 && r.color_index == 0));
        assert!(rows[0].incoming_edges.is_empty());
        assert_eq!(rows[1].incoming_edges.len(), 1);
        assert!(rows[2].outgoing_edges.is_empty());
        assert_eq!(layout.max_lanes(), 1);
    }

    #[test]
    fn merge_commit_branches_and_converges_cleanly() {
        let mut layout = IncrementalGraphLayout::new();
        let rows = layout.push_batch(&[
            make_commit(4, &[3, 2]), // merge
            make_commit(3, &[1]),    // main
            make_commit(2, &[1]),    // feature
            make_commit(1, &[]),     // base
        ]);

        assert!(rows[0].is_merge);
        assert_eq!(rows[0].lane, 0);
        assert_eq!(rows[0].outgoing_edges.len(), 2);
        assert_eq!(rows[0].outgoing_edges[1].to_lane, 1);

        // Row 1 (main) should have lane 1 passing through untouched.
        assert_eq!(rows[1].lane, 0);
        assert_eq!(rows[1].pass_through_lanes.len(), 1);
        assert_eq!(rows[1].pass_through_lanes[0].lane, 1);

        // Row 2 (feature) curves back into lane 0 (already tracking base commit 1).
        assert_eq!(rows[2].lane, 1);
        assert_eq!(rows[2].outgoing_edges.len(), 1);
        assert_eq!(rows[2].outgoing_edges[0].from_lane, 1);
        assert_eq!(rows[2].outgoing_edges[0].to_lane, 0);

        // Base commit lands cleanly on lane 0 with no leftover lanes.
        assert_eq!(rows[3].lane, 0);
        assert!(rows[3].pass_through_lanes.is_empty());
        assert!(rows[3].outgoing_edges.is_empty());
    }

    #[test]
    fn octopus_merge_handles_three_parents() {
        let mut layout = IncrementalGraphLayout::new();
        let merge = layout.push_commit(&make_commit(10, &[9, 8, 7]));
        assert!(merge.is_merge);
        assert_eq!(merge.outgoing_edges.len(), 3);
        assert_eq!(merge.outgoing_edges[0].to_lane, 0);
        assert_eq!(merge.outgoing_edges[1].to_lane, 1);
        assert_eq!(merge.outgoing_edges[2].to_lane, 2);
        assert_eq!(layout.max_lanes(), 3);
    }

    #[test]
    fn incremental_pagination_is_100_percent_deterministic() {
        // Construct a 30-commit history with repeated feature branches & merges.
        let mut commits = Vec::new();
        for i in (1..=30).rev() {
            if i % 6 == 0 && i > 6 {
                commits.push(make_commit(i, &[i - 1, i - 2]));
            } else if i > 1 {
                commits.push(make_commit(i, &[i - 1]));
            } else {
                commits.push(make_commit(1, &[]));
            }
        }

        let mut single_shot = IncrementalGraphLayout::new();
        let expected = single_shot.push_batch(&commits);

        let mut paged = IncrementalGraphLayout::new();
        let mut actual = Vec::new();
        for chunk in commits.chunks(7) {
            actual.extend(paged.push_batch(chunk));
        }

        assert_eq!(actual, expected);
        assert_eq!(paged.max_lanes(), single_shot.max_lanes());
    }
}
