//! TwoStep cluster (Algorithms Guide: "TwoStep Cluster Algorithms"; Chiu et al. 2001). Records
//! are pre-clustered into the leaf entries of a cluster-feature (CF) tree, the leaf entries are
//! merged agglomeratively by the log-likelihood distance, and the number of clusters is fixed or
//! chosen from BIC/AIC and the merge distances.
//!
//! Rules settled against `oracle/models/twostep_default` and `oracle/twostep/*`
//! (`xtask/oracle/probes/twostep_streams.py`):
//! - Records with a missing input are left out. A categorical input with fewer than two
//!   categories among the remaining records is dropped (`ts_drug8`: `Cholesterol` is constant).
//! - A cluster v of N_v records has xi_v = -N_v (sum_k 1/2 ln(D_k + s2_vk) + sum_k E_vk), with
//!   s2_vk the maximum-likelihood variance of continuous field k in the cluster, E_vk the entropy
//!   of categorical field k, and D_k the field's sample variance over the training records when
//!   `standardize` is set (the guide's standardized form, in original units), else 1 (`ts_nostd`).
//!   The distance between clusters is xi_i + xi_j - xi_<i,j>; the 15 merge distances of every
//!   oracle (`X-Distances`) match to 1e-12 with each distinct record its own leaf entry, as the
//!   initial threshold 0 gives.
//! - BIC(J) = -2 sum_j xi_j + m_J ln N and AIC(J) = -2 sum_j xi_j + 2 m_J, with
//!   m_J = J (2 K_A + sum_k (L_k - 1)) (`X-CriterionIndex`).
//! - Automatic number of clusters: with dC(J) = C(J) - C(J + 1), one cluster when dC(1) < 0;
//!   otherwise the initial estimate is the smallest J with dC(J) / dC(1) < 0.04 (the largest
//!   number when none is), and R2(J) = d_J / d_(J+1) over J from the minimum to the smaller of the
//!   estimate and the maximum, where d_J is the distance of the merge that leaves J - 1 clusters.
//!   Of the two largest ratios the larger J wins unless the largest ratio exceeds the second by a
//!   factor over 1.15 (`twostep_default`: 5, `ts_aic`: 12, `ts_range3_6`: 5, `ts_nostd`: 4,
//!   `ts_drug50`: 3, `ts_drug_cont`: 4).
//! - The model saves the clusters' sizes, means, sample variances and category counts from the
//!   hierarchical merge; scoring then assigns each record to its nearest cluster, which can differ
//!   from the merge (`ts_drug50`: 17/24/9 in the model, 19/22/9 scored).
//! - Categories are ordered true then false for flags, as the Type lists them otherwise
//!   (`twostep_default`: `M F`, `NORMAL HIGH`). Clusters are named `<label>-<n>`, or `n` with
//!   numeric labels (`ts_label_prefix`, `ts_label_number`).
//!
//! - CF-tree numbering: a full node (8 entries) is split before the next insertion descends
//!   through it, absorbs into it, or adds a distinct leaf entry. Split the existing 8 entries,
//!   then insert the new entry into the nearer half, using each half's complete CF
//!   (`ts_prefix9`..`ts_prefix19`; splitting full leaves before absorption is also required when
//!   threshold > 0, `cube320`, `cube324`, `line320`). This applies to inner nodes too: waiting
//!   for a ninth child gives a different traversal (`ts_leaves60/100/200`). A child's two
//!   replacement entries occupy its old position in the parent, first seed's half followed by
//!   second seed's (`ts_leaves20`).
//! - Split redistribution starts with the farthest pair, in entry order, one seed per half.
//!   Among the remaining entries, take the one maximizing |d(entry, left) - d(entry, right)|,
//!   append it to the nearer half, update that half's CF, and repeat. Distances use the growing
//!   groups, not fixed seeds. In `ts_prefix9`, redistributing `7 1 5 3 6 4` gives `0 5 3 6` and
//!   `2 7 1 4`, then record 8 joins the latter. `ts_prefix17` instead redistributes
//!   `7 1 6 5 3 4`, explaining its `0 6 5 3` first half with the same eventual members.
//! - Traverse children left to right, depth first, retaining each leaf's entry order. The
//!   hierarchical step preserves the lower position when merging; surviving clusters receive
//!   consecutive names in that order. Every position matches in all 21 one-cluster-per-record
//!   probes (`ts_prefix3`..`ts_prefix19`, `ts_leaves20/60/100/200`: 567 positions), and both the
//!   partitions and names match in all 42 oracle streams (`crates/exec/tests/models_twostep.rs`).
//!
//! GAP: exact ties in seed selection, redistribution preference and assignment are not isolated
//! by these probes. We retain the first pair/candidate, and choose the first half on a tie.
//! The singleton probes also do not distinguish splitting an inner node immediately upon
//! reaching 8 children from splitting it before the next insertion; we use the latter. Prefix
//! probes ending at that boundary with fixed standardization would distinguish the timings.
//! Outlier handling and the Euclidean distance are not implemented.
//!
//! CF-tree rebuilds. The rules were derived from Modeler's leaf entries (Modeler refuses more
//! clusters than the tree has leaf entries, so asking for as many as it accepts shows them all):
//!
//! - The limit is on nodes, not levels: the tree may grow deeper than three levels, and is
//!   rebuilt before a record is inserted when it has 73 (1 + 8 + 64) nodes or more. This is
//!   checked once per record, even if the rebuilt tree is still that large.
//! - The new threshold is the smallest distance above the current one between two entries of
//!   the most crowded leaf: from the root, take the child with the most entries, among equals
//!   the one with the most records, then the first. If that leaf has no such pair, all leaf
//!   entries are searched (never observed).
//! - The rebuild inserts all leaf entries, left to right, into an empty tree in the usual way.
//!
//! `team/cluster_analysis` (850 records) matches Modeler exactly, as do 12 of 14 further data sets
//! that the rules were not derived from (probe `twostep_rebuild`: 450 to 20000 records, up to 6
//! continuous and 3 categorical inputs, fixed and automatic cluster numbers, with and without
//! standardization). The other two (uniform data in two fields; integers with many ties) give
//! different clusters, so a rebuilt model stays marked `approximate`, and a linked nugget that
//! saved Modeler's model of the same records keeps scoring with that one. Data that need no
//! rebuild are unaffected.

use crate::AlgoError;
use crate::common::{data_field, field_categories, mining_field};
use dms_pmml::{
    Cluster, ClusteringField, ClusteringModel, CompareFunction, ComparisonMeasure, MeasureKind,
    Metric, MiningFunction, Model, ModelClass, ModelHeader, OpType, Pmml, Usage,
};
use dms_types::{Measurement, Storage, Table, Value, ValueSpec};

/// The criterion that chooses the number of clusters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Criterion {
    Bic,
    Aic,
}

/// Settings of a TwoStep build node (Modeler's defaults in [`Default`]).
#[derive(Debug, Clone, PartialEq)]
pub struct TwoStepSettings {
    /// `standardize` (default true).
    pub standardize: bool,
    /// `cluster_num_auto` (default true): choose the number of clusters.
    pub auto_clusters: bool,
    /// `min_num_clusters`, `max_num_clusters` (2, 15): the automatic range.
    pub min_clusters: usize,
    pub max_clusters: usize,
    /// `num_clusters` (10): the fixed number.
    pub clusters: usize,
    pub criterion: Criterion,
    /// `label_prefix` (default `cluster`).
    pub label: String,
    /// `cluster_label` `Number`: clusters named `1`, `2`, ...
    pub numeric_labels: bool,
    /// The model name (`modelName`).
    pub name: Option<String>,
}

impl Default for TwoStepSettings {
    fn default() -> Self {
        TwoStepSettings {
            standardize: true,
            auto_clusters: true,
            min_clusters: 2,
            max_clusters: 15,
            clusters: 10,
            criterion: Criterion::Bic,
            label: "cluster".into(),
            numeric_labels: false,
            name: None,
        }
    }
}

/// Leaf and inner nodes split their existing entries at this capacity (`maxBranch`).
const MAX_BRANCH: usize = 8;
/// Nominal levels of the CF tree (`maxLevel`), setting [`MAX_NODES`].
const MAX_LEVEL: usize = 3;
/// Node count at which the CF tree is rebuilt before the next insertion
/// (`1 + MAX_BRANCH + ... + MAX_BRANCH^(MAX_LEVEL - 1) = 73`).
const MAX_NODES: usize = {
    let mut total = 0;
    let mut level_nodes = 1;
    let mut level = 0;
    while level < MAX_LEVEL {
        total += level_nodes;
        level_nodes *= MAX_BRANCH;
        level += 1;
    }
    total
};

/// One input: continuous, or categorical with its categories.
enum Input {
    Continuous {
        position: usize,
    },
    Categorical {
        position: usize,
        categories: Vec<String>,
    },
}

/// The sufficient statistics of a set of records.
#[derive(Debug, Clone)]
pub(crate) struct Cf {
    pub(crate) n: f64,
    pub(crate) sum: Vec<f64>,
    pub(crate) sum_sq: Vec<f64>,
    pub(crate) counts: Vec<Vec<f64>>,
}

impl Cf {
    pub(crate) fn add(&self, other: &Cf) -> Cf {
        let zip = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(x, y)| x + y).collect();
        Cf {
            n: self.n + other.n,
            sum: zip(&self.sum, &other.sum),
            sum_sq: zip(&self.sum_sq, &other.sum_sq),
            counts: self
                .counts
                .iter()
                .zip(&other.counts)
                .map(|(a, b)| zip(a, b))
                .collect(),
        }
    }

    /// xi = -n (sum_k 1/2 ln(D_k + var_k) + sum_k entropy_k).
    pub(crate) fn log_likelihood(&self, deltas: &[f64]) -> f64 {
        let mut total = 0.0;
        for ((delta, sum), sum_sq) in deltas.iter().zip(&self.sum).zip(&self.sum_sq) {
            let mean = sum / self.n;
            let var = (sum_sq / self.n - mean * mean).max(0.0);
            total += 0.5 * (delta + var).ln();
        }
        for counts in &self.counts {
            for &count in counts {
                if count > 0.0 {
                    let p = count / self.n;
                    total -= p * p.ln();
                }
            }
        }
        -self.n * total
    }
}

/// The log-likelihood distance and its parts.
struct Measure<'a> {
    deltas: &'a [f64],
}

impl Measure<'_> {
    fn distance(&self, a: &Cf, b: &Cf) -> f64 {
        a.log_likelihood(self.deltas) + b.log_likelihood(self.deltas)
            - a.add(b).log_likelihood(self.deltas)
    }
}

enum Node {
    /// Entries absorb records within the current distance threshold.
    Leaf(Vec<Cf>),
    Inner(Vec<(Cf, Node)>),
}

impl Node {
    fn summary(&self) -> Option<Cf> {
        let mut cfs: Box<dyn Iterator<Item = &Cf>> = match self {
            Node::Leaf(entries) => Box::new(entries.iter()),
            Node::Inner(children) => Box::new(children.iter().map(|(cf, _)| cf)),
        };
        let first = cfs.next()?.clone();
        Some(cfs.fold(first, |acc, cf| acc.add(cf)))
    }

    fn len(&self) -> usize {
        match self {
            Node::Leaf(entries) => entries.len(),
            Node::Inner(children) => children.len(),
        }
    }

    /// Splits full nodes before descending, absorbing, or adding a distinct leaf entry. A child's
    /// two replacement entries stay adjacent in the parent, with the first seed's half first.
    fn insert(
        &mut self,
        record: Cf,
        measure: &Measure<'_>,
        threshold: f64,
    ) -> Result<Option<(Node, Node)>, AlgoError> {
        if self.len() >= MAX_BRANCH {
            let (mut left, mut right) = self.split(measure)?;
            let (Some(l), Some(r)) = (left.summary(), right.summary()) else {
                return Err(AlgoError::Data("an empty CF-tree split".into()));
            };
            let target = if measure.distance(&record, &l) <= measure.distance(&record, &r) {
                &mut left
            } else {
                &mut right
            };
            // Both seeds own an entry, so each half has at most MAX_BRANCH - 1 entries.
            // Descending may split a child, but cannot split this half on the same insertion.
            if target.insert(record, measure, threshold)?.is_some() {
                return Err(AlgoError::Data(
                    "a CF-tree split did not free an entry".into(),
                ));
            }
            return Ok(Some((left, right)));
        }
        match self {
            Node::Leaf(entries) => {
                if !absorb(entries, &record, measure, threshold) {
                    entries.push(record);
                }
            }
            Node::Inner(children) => {
                let (k, _) = closest(children.iter().map(|(cf, _)| cf), &record, measure)
                    .ok_or_else(|| AlgoError::Data("an empty CF-tree inner node".into()))?;
                let child = children
                    .get_mut(k)
                    .ok_or_else(|| AlgoError::Data("no closest CF-tree child".into()))?;
                match child.1.insert(record, measure, threshold)? {
                    None => {
                        child.0 = child
                            .1
                            .summary()
                            .ok_or_else(|| AlgoError::Data("an empty CF-tree child".into()))?;
                    }
                    Some((left, right)) => {
                        let (Some(l), Some(r)) = (left.summary(), right.summary()) else {
                            return Err(AlgoError::Data("an empty CF-tree child split".into()));
                        };
                        children.splice(k..=k, [(l, left), (r, right)]);
                    }
                }
            }
        }
        Ok(None)
    }

    /// Inserts `record` at the root, adding a new two-child root when the current root splits.
    fn insert_root(
        &mut self,
        record: Cf,
        measure: &Measure<'_>,
        threshold: f64,
    ) -> Result<(), AlgoError> {
        if let Some((left, right)) = self.insert(record, measure, threshold)? {
            let (Some(l), Some(r)) = (left.summary(), right.summary()) else {
                return Err(AlgoError::Data("an empty CF-tree node".into()));
            };
            *self = Node::Inner(vec![(l, left), (r, right)]);
        }
        Ok(())
    }

    /// Seeds are the farthest pair. Redistribute by the greatest distance preference, updating
    /// the chosen group's CF after each transfer (see the module docs).
    fn split(&mut self, measure: &Measure<'_>) -> Result<(Node, Node), AlgoError> {
        match self {
            Node::Leaf(entries) => {
                let (a, b) = farthest(entries, measure);
                let (left, right) = partition(std::mem::take(entries), a, b, |cf| cf, measure)?;
                Ok((Node::Leaf(left), Node::Leaf(right)))
            }
            Node::Inner(children) => {
                let cfs: Vec<Cf> = children.iter().map(|(cf, _)| cf.clone()).collect();
                let (a, b) = farthest(&cfs, measure);
                let (left, right) =
                    partition(std::mem::take(children), a, b, |(cf, _)| cf, measure)?;
                Ok((Node::Inner(left), Node::Inner(right)))
            }
        }
    }

    /// Total nodes in the subtree, leaves and inner nodes included.
    fn node_count(&self) -> usize {
        match self {
            Node::Leaf(_) => 1,
            Node::Inner(children) => {
                1 + children
                    .iter()
                    .map(|(_, child)| child.node_count())
                    .sum::<usize>()
            }
        }
    }

    /// The leaf entries of every leaf, left to right.
    fn leaf_lists<'a>(&'a self, out: &mut Vec<&'a [Cf]>) {
        match self {
            Node::Leaf(entries) => out.push(entries),
            Node::Inner(children) => {
                for (_, child) in children {
                    child.leaf_lists(out);
                }
            }
        }
    }

    /// Rebuilds the CF tree at a larger threshold by re-inserting all existing leaf entries, in
    /// left-to-right leaf order, into an empty tree with normal splitting and absorption.
    fn rebuilt(self, measure: &Measure<'_>, threshold: f64) -> Result<Node, AlgoError> {
        let mut entries = Vec::new();
        self.leaves(&mut entries);
        let mut new = Node::Leaf(Vec::new());
        for entry in entries {
            crate::check_cancelled()?;
            new.insert_root(entry, measure, threshold)?;
        }
        Ok(new)
    }

    /// The threshold for the next rebuild (see the module docs). Descends from the root by
    /// taking the child with the most entries (`child.len()`), breaking ties by record count
    /// (`cf.n`) and retaining the first child on an exact tie. Falls back to all leaf entries
    /// when that leaf has no pair above the current threshold.
    fn next_threshold(&self, measure: &Measure<'_>, current: f64) -> f64 {
        let mut node = self;
        while let Node::Inner(children) = node {
            let mut crowded: Option<(usize, f64, &Node)> = None;
            for (cf, child) in children {
                let better = crowded.is_none_or(|(most_len, most_n, _)| {
                    child.len() > most_len || (child.len() == most_len && cf.n > most_n)
                });
                if better {
                    crowded = Some((child.len(), cf.n, child));
                }
            }
            let Some((_, _, child)) = crowded else {
                break;
            };
            node = child;
        }
        let nearest = match node {
            Node::Leaf(entries) => nearest_pair_above(entries, measure, current),
            Node::Inner(_) => None,
        };
        nearest
            .or_else(|| {
                let mut lists = Vec::new();
                self.leaf_lists(&mut lists);
                let all: Vec<Cf> = lists.into_iter().flatten().cloned().collect();
                nearest_pair_above(&all, measure, current)
            })
            .unwrap_or(current * 2.0 + 1e-6)
    }

    fn leaves(self, out: &mut Vec<Cf>) {
        match self {
            Node::Leaf(entries) => out.extend(entries),
            Node::Inner(children) => {
                for (_, child) in children {
                    child.leaves(out);
                }
            }
        }
    }
}

/// Adds `record` to the nearest entry when it is within `threshold` of it.
fn absorb(entries: &mut [Cf], record: &Cf, measure: &Measure<'_>, threshold: f64) -> bool {
    if let Some((k, d)) = closest(entries.iter(), record, measure)
        && d <= threshold
        && let Some(entry) = entries.get_mut(k)
    {
        *entry = entry.add(record);
        return true;
    }
    false
}

/// The smallest distance above `threshold` between two of the entries.
fn nearest_pair_above(entries: &[Cf], measure: &Measure<'_>, threshold: f64) -> Option<f64> {
    let mut best: Option<f64> = None;
    for (i, a) in entries.iter().enumerate() {
        for b in entries.iter().skip(i + 1) {
            let d = measure.distance(a, b);
            if d > threshold && best.is_none_or(|least| d < least) {
                best = Some(d);
            }
        }
    }
    best
}

fn closest<'a>(
    cfs: impl Iterator<Item = &'a Cf>,
    record: &Cf,
    measure: &Measure<'_>,
) -> Option<(usize, f64)> {
    let mut best: Option<(usize, f64)> = None;
    for (k, cf) in cfs.enumerate() {
        if crate::check_cancelled().is_err() {
            return None;
        }
        let d = measure.distance(cf, record);
        if best.is_none_or(|(_, b)| d < b) {
            best = Some((k, d));
        }
    }
    best
}

fn farthest(cfs: &[Cf], measure: &Measure<'_>) -> (usize, usize) {
    let mut best = (0, 1, f64::NEG_INFINITY);
    for a in 0..cfs.len() {
        for b in a + 1..cfs.len() {
            let d = measure.distance(&cfs[a], &cfs[b]);
            if d > best.2 {
                best = (a, b, d);
            }
        }
    }
    (best.0, best.1)
}

fn partition<T>(
    items: Vec<T>,
    a: usize,
    b: usize,
    cf: impl Fn(&T) -> &Cf,
    measure: &Measure<'_>,
) -> Result<(Vec<T>, Vec<T>), AlgoError> {
    let seed = |k| {
        items
            .get(k)
            .map(|item| cf(item).clone())
            .ok_or_else(|| AlgoError::Data("no CF-tree split seed".into()))
    };
    let mut left_cf = seed(a)?;
    let mut right_cf = seed(b)?;
    if a == b {
        return Err(AlgoError::Data(
            "identical CF-tree split seed indices".into(),
        ));
    }
    let mut left = Vec::new();
    let mut right = Vec::new();
    let mut pending = Vec::new();
    for (k, item) in items.into_iter().enumerate() {
        crate::check_cancelled()?;
        if k == a {
            left.push(item);
        } else if k == b {
            right.push(item);
        } else {
            pending.push(item);
        }
    }
    while !pending.is_empty() {
        crate::check_cancelled()?;
        let mut best: Option<(usize, f64, f64, f64)> = None;
        for (k, item) in pending.iter().enumerate() {
            let dl = measure.distance(cf(item), &left_cf);
            let dr = measure.distance(cf(item), &right_cf);
            let preference = (dl - dr).abs();
            if best.is_none_or(|(_, _, _, d)| preference > d) {
                best = Some((k, dl, dr, preference));
            }
        }
        let Some((k, dl, dr, _)) = best else {
            return Err(AlgoError::Data("no CF-tree split candidate".into()));
        };
        // k comes from pending.iter(); stable removal retains the order of tied candidates.
        let item = pending.remove(k);
        if dl <= dr {
            left_cf = left_cf.add(cf(&item));
            left.push(item);
        } else {
            right_cf = right_cf.add(cf(&item));
            right.push(item);
        }
    }
    Ok((left, right))
}

/// Trains a TwoStep model on the `inputs` of `table`.
pub fn train(
    table: &Table,
    inputs: &[usize],
    settings: &TwoStepSettings,
) -> Result<Pmml, AlgoError> {
    crate::check_cancelled()?;
    let fields = table.model().fields();
    let missing = |position: usize, value: Option<&Value>| match value {
        None | Some(Value::Null) => true,
        Some(v) => fields.get(position).is_none_or(|f| f.is_missing(v)),
    };
    let rows: Vec<&Vec<Value>> = table
        .rows()
        .iter()
        .filter(|row| inputs.iter().all(|&p| !missing(p, row.get(p))))
        .collect();
    if rows.is_empty() {
        return Err(AlgoError::Data("no records without missing inputs".into()));
    }
    let n = rows.len() as f64;

    let mut columns = Vec::new();
    for &position in inputs {
        crate::check_cancelled()?;
        let field = fields
            .get(position)
            .ok_or_else(|| AlgoError::Data(format!("no field at position {position}")))?;
        if field.measurement == Measurement::Continuous {
            if !matches!(field.storage, Storage::Integer | Storage::Real) {
                return Err(AlgoError::Unsupported(format!(
                    "TwoStep input {} with non-numeric storage",
                    field.name
                )));
            }
            columns.push(Input::Continuous { position });
            continue;
        }
        let mut categories = field_categories(table, position);
        if matches!(field.values, ValueSpec::Flag { .. }) {
            categories.reverse();
        }
        for row in &rows {
            if let Some(value) = row.get(position).map(Value::to_string)
                && !categories.contains(&value)
            {
                categories.push(value);
            }
        }
        let seen = categories
            .iter()
            .filter(|c| {
                rows.iter()
                    .any(|row| row.get(position).is_some_and(|v| v.to_string() == **c))
            })
            .count();
        if seen >= 2 {
            columns.push(Input::Categorical {
                position,
                categories,
            });
        }
    }

    // Records as CFs, the continuous deltas.
    let record_cf = |row: &Vec<Value>| -> Cf {
        let mut sum = Vec::new();
        let mut counts = Vec::new();
        for column in &columns {
            match column {
                Input::Continuous { position } => {
                    sum.push(row.get(*position).and_then(Value::as_f64).unwrap_or(0.0));
                }
                Input::Categorical {
                    position,
                    categories,
                } => {
                    let text = row.get(*position).map(Value::to_string);
                    counts.push(
                        categories
                            .iter()
                            .map(|c| if text.as_deref() == Some(c) { 1.0 } else { 0.0 })
                            .collect(),
                    );
                }
            }
        }
        let sum_sq = sum.iter().map(|x| x * x).collect();
        Cf {
            n: 1.0,
            sum,
            sum_sq,
            counts,
        }
    };
    let records: Vec<Cf> = rows.iter().map(|row| record_cf(row)).collect();
    let mut deltas = Vec::new();
    for k in 0..records[0].sum.len() {
        crate::check_cancelled()?;
        if !settings.standardize {
            deltas.push(1.0);
            continue;
        }
        let mean = records.iter().map(|r| r.sum[k]).sum::<f64>() / n;
        let var = records
            .iter()
            .map(|r| (r.sum[k] - mean).powi(2))
            .sum::<f64>()
            / (n - 1.0);
        if var.is_nan() || var <= 0.0 {
            return Err(AlgoError::Unsupported(
                "TwoStep with a constant continuous input".into(),
            ));
        }
        deltas.push(var);
    }
    let parameters = (2 * k_a(&columns) + levels_sum(&columns, &rows)) as f64;
    let (clusters, rebuilt) = cluster(records, &deltas, parameters, settings)?;
    let mut trained = pmml(table, &columns, &deltas, clusters, settings);
    if let Model::Clustering(model) = &mut trained.model {
        model.approximate = rebuilt;
    }
    Ok(trained)
}

fn k_a(columns: &[Input]) -> usize {
    columns
        .iter()
        .filter(|c| matches!(c, Input::Continuous { .. }))
        .count()
}

fn levels_sum(columns: &[Input], rows: &[&Vec<Value>]) -> usize {
    columns
        .iter()
        .map(|c| match c {
            Input::Categorical {
                categories,
                position,
            } => rows
                .iter()
                .filter_map(|row| row.get(*position).map(Value::to_string))
                .fold(Vec::<String>::new(), |mut seen, v| {
                    if !seen.contains(&v) && categories.contains(&v) {
                        seen.push(v);
                    }
                    seen
                })
                .len()
                .saturating_sub(1),
            Input::Continuous { .. } => 0,
        })
        .sum()
}

/// Steps 1 and 2 on records given as one-record CFs: the CF tree, the agglomerative merge and
/// the number of clusters. `parameters` is the criterion's parameter count per cluster,
/// 2 K_A + sum_k (L_k - 1). The flag tells whether the tree had to be rebuilt, which makes the
/// result approximate.
pub(crate) fn cluster(
    records: Vec<Cf>,
    deltas: &[f64],
    parameters: f64,
    settings: &TwoStepSettings,
) -> Result<(Vec<Cf>, bool), AlgoError> {
    let n = records.len() as f64;
    let measure = Measure { deltas };

    // Step 1: the CF tree.
    let mut root = Node::Leaf(Vec::new());
    let mut threshold = 0.0;
    for record in records {
        crate::check_cancelled()?;
        if root.node_count() >= MAX_NODES {
            threshold = root.next_threshold(&measure, threshold);
            root = root.rebuilt(&measure, threshold)?;
        }
        root.insert_root(record, &measure, threshold)?;
    }
    let mut leaves = Vec::new();
    root.leaves(&mut leaves);

    // Step 2: agglomerative clustering of the leaf entries.
    let keep = if settings.auto_clusters {
        settings.max_clusters.max(1)
    } else {
        settings.clusters.max(1)
    };
    let (solutions, distances) = agglomerate(leaves, &measure, keep)?;
    let criterion = |j: usize| -> Option<f64> {
        let clusters = solutions.get(&j)?;
        let fit: f64 = clusters.iter().map(|c| c.log_likelihood(deltas)).sum();
        let penalty = match settings.criterion {
            Criterion::Bic => j as f64 * parameters * n.ln(),
            Criterion::Aic => 2.0 * j as f64 * parameters,
        };
        Some(-2.0 * fit + penalty)
    };
    let count = if settings.auto_clusters {
        choose(settings, &criterion, &distances)
    } else {
        settings.clusters
    };
    let clusters = solutions.get(&count).cloned().ok_or_else(|| {
        AlgoError::Data(format!(
            "cannot build {count} clusters from {} distinct records",
            distances.len()
        ))
    })?;
    Ok((clusters, threshold > 0.0))
}

/// Merges the leaf entries down to one cluster. Returns the solutions with at most `keep`
/// clusters by size, and `distances[j]`: the distance of the merge that leaves `j` clusters.
type Agglomeration = (std::collections::BTreeMap<usize, Vec<Cf>>, Vec<f64>);

fn agglomerate(
    leaves: Vec<Cf>,
    measure: &Measure<'_>,
    keep: usize,
) -> Result<Agglomeration, AlgoError> {
    let mut solutions = std::collections::BTreeMap::new();
    let mut clusters = leaves;
    let mut distances = vec![0.0; clusters.len()];
    let mut matrix: Vec<Vec<f64>> = (0..clusters.len())
        .map(|i| {
            crate::check_cancelled()?;
            Ok((0..clusters.len())
                .map(|j| {
                    if j > i {
                        measure.distance(&clusters[i], &clusters[j])
                    } else {
                        0.0
                    }
                })
                .collect())
        })
        .collect::<Result<_, AlgoError>>()?;
    if clusters.len() <= keep {
        solutions.insert(clusters.len(), clusters.clone());
    }
    while clusters.len() > 1 {
        crate::check_cancelled()?;
        let mut best = (0, 1, f64::INFINITY);
        for (i, row) in matrix.iter().enumerate() {
            crate::check_cancelled()?;
            for (j, &d) in row.iter().enumerate().skip(i + 1) {
                if d < best.2 {
                    best = (i, j, d);
                }
            }
        }
        let (a, b, d) = best;
        clusters[a] = clusters[a].add(&clusters[b]);
        clusters.remove(b);
        matrix.remove(b);
        for row in &mut matrix {
            row.remove(b);
        }
        for j in 0..clusters.len() {
            if j != a {
                let (lo, hi) = (a.min(j), a.max(j));
                matrix[lo][hi] = measure.distance(&clusters[lo], &clusters[hi]);
            }
        }
        distances[clusters.len()] = d;
        if clusters.len() <= keep {
            solutions.insert(clusters.len(), clusters.clone());
        }
    }
    Ok((solutions, distances))
}

/// The automatic number of clusters (see the module docs).
fn choose(
    settings: &TwoStepSettings,
    criterion: &dyn Fn(usize) -> Option<f64>,
    distances: &[f64],
) -> usize {
    let max = settings.max_clusters.max(1);
    let min = settings.min_clusters.clamp(1, max);
    let values: Vec<f64> = (1..=max).map_while(criterion).collect();
    let n = values.len();
    if n < 2 {
        return min.min(n.max(1));
    }
    let change = |j: usize| values[j - 1] - values[j];
    let first = change(1);
    if first < 0.0 {
        return 1;
    }
    let estimate = (1..n).find(|&j| change(j) / first < 0.04).unwrap_or(n);
    // d_j: the merge that leaves j - 1 clusters.
    let d = |j: usize| distances.get(j - 1).copied().unwrap_or(0.0);
    let mut ratios: Vec<(usize, f64)> = (min.max(2)..=estimate.min(max))
        .filter(|&j| j < max && j < distances.len() && d(j + 1) > 0.0)
        .map(|j| (j, d(j) / d(j + 1)))
        .collect();
    ratios.sort_by(|x, y| y.1.total_cmp(&x.1));
    match ratios.as_slice() {
        [] => min,
        [(j, _)] => *j,
        [(j1, r1), (j2, r2), ..] => {
            if r1 / r2 > 1.15 {
                *j1
            } else {
                (*j1).max(*j2)
            }
        }
    }
}

fn pmml(
    table: &Table,
    columns: &[Input],
    deltas: &[f64],
    clusters: Vec<Cf>,
    settings: &TwoStepSettings,
) -> Pmml {
    let fields = table.model().fields();
    let mut data_dictionary = Vec::new();
    let mut clustering_fields = Vec::new();
    let mut continuous = 0;
    for column in columns {
        let (position, values) = match column {
            Input::Continuous { position } => (*position, Vec::new()),
            Input::Categorical {
                position,
                categories,
            } => (*position, categories.clone()),
        };
        if let Some(mut field) = data_field(table, position) {
            if let Input::Categorical { .. } = column {
                field.values = values;
                field.optype = OpType::Categorical;
            } else {
                field.optype = OpType::Continuous;
            }
            data_dictionary.push(field);
        }
        let name = fields[position].name.clone();
        match column {
            Input::Continuous { .. } => {
                clustering_fields.push(ClusteringField {
                    field: name,
                    weight: deltas[continuous],
                    compare: None,
                    is_center_field: true,
                });
                continuous += 1;
            }
            Input::Categorical { .. } => clustering_fields.push(ClusteringField {
                field: name,
                weight: 1.0,
                compare: None,
                is_center_field: false,
            }),
        }
    }
    let categorical_names: Vec<String> = columns
        .iter()
        .filter_map(|c| match c {
            Input::Categorical { position, .. } => Some(fields[*position].name.clone()),
            Input::Continuous { .. } => None,
        })
        .collect();
    let clusters = clusters
        .into_iter()
        .enumerate()
        .map(|(index, cf)| {
            let name = if settings.numeric_labels {
                (index + 1).to_string()
            } else {
                format!("{}-{}", settings.label, index + 1)
            };
            let center = cf.sum.iter().map(|s| s / cf.n).collect();
            let variances = cf
                .sum
                .iter()
                .zip(&cf.sum_sq)
                .map(|(s, ss)| {
                    if cf.n > 1.0 {
                        ((ss - s * s / cf.n) / (cf.n - 1.0)).max(0.0)
                    } else {
                        0.0
                    }
                })
                .collect();
            Cluster {
                id: None,
                name: Some(name),
                size: Some(cf.n),
                center,
                variances,
                category_counts: categorical_names.iter().cloned().zip(cf.counts).collect(),
                mean_distance: None,
                map_position: None,
            }
        })
        .collect();
    let header = ModelHeader {
        name: settings.name.clone(),
        function: MiningFunction::Clustering,
        algorithm: Some("TwoStep".into()),
        mining_schema: columns
            .iter()
            .filter_map(|c| match c {
                Input::Continuous { position } | Input::Categorical { position, .. } => {
                    mining_field(table, *position, Usage::Active)
                }
            })
            .collect(),
        output: Vec::new(),
        local_transformations: Vec::new(),
    };
    Pmml {
        version: "4.3".into(),
        data_dictionary,
        transformations: Vec::new(),
        functions: Vec::new(),
        model: Model::Clustering(ClusteringModel {
            header,
            model_class: ModelClass::DistributionBased,
            measure: ComparisonMeasure {
                kind: MeasureKind::Distance,
                metric: Metric::Euclidean,
                compare: CompareFunction::AbsDiff,
                log_likelihood: true,
            },
            fields: clustering_fields,
            clusters,
            missing_weights: Vec::new(),
            anomaly_cutoff: None,
            approximate: false,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 3000 distinct records, far more than the 512 leaf entries a three-level tree holds,
    /// in three well separated groups that arrive mixed.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn rebuilding_the_tree_keeps_separate_groups_apart() {
        let records: Vec<Cf> = (0..3000_u32)
            .map(|i| {
                let group = f64::from(i % 3);
                let spread = |step: u32| f64::from(i.wrapping_mul(step) % 997) / 997.0;
                let sum = vec![20.0 * group + spread(613), -15.0 * group + spread(389)];
                let sum_sq = sum.iter().map(|x| x * x).collect();
                Cf {
                    n: 1.0,
                    sum,
                    sum_sq,
                    counts: Vec::new(),
                }
            })
            .collect();
        let settings = TwoStepSettings {
            auto_clusters: false,
            clusters: 3,
            ..TwoStepSettings::default()
        };
        let (clusters, rebuilt) = cluster(records, &[268.0, 150.0], 4.0, &settings).unwrap();
        assert!(rebuilt);
        let mut found: Vec<(f64, f64)> = clusters.iter().map(|c| (c.sum[0] / c.n, c.n)).collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (group, (mean, size)) in found.iter().enumerate() {
            assert!((mean - 20.0 * group as f64 - 0.5).abs() < 0.1, "{found:?}");
            assert_eq!(*size, 1000.0, "{found:?}");
        }
    }
}
