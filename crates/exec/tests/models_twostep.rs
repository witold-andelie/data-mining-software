//! TwoStep end to end: each `corpus/twostep/*` probe stream and `models/twostep_default` trains
//! its build node, and the nugget scores the training records with that model. The clusters must
//! hold the same records and have the same names as Modeler's in all 42 established cases (the
//! CF-tree ordering rules in `dms_algo::twostep`).

#![cfg(feature = "corpus")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test helpers fail loudly"
)]

mod support;

use dms_exec::{ExecContext, FileResolver, NodeOutput, Plan};
use dms_stream::Stream;
use dms_strfmt::ArchiveLimits;
use dms_types::Table;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

/// Cases whose cluster names equal Modeler's.
const SAME_NAMES: &[&str] = &[
    "twostep_default",
    "ts_aic",
    "ts_drug100",
    "ts_drug130",
    "ts_drug160",
    "ts_drug20",
    "ts_drug50",
    "ts_drug60",
    "ts_drug70",
    "ts_drug8",
    "ts_drug80",
    "ts_drug8_cont",
    "ts_drug8_rev",
    "ts_drug9",
    "ts_drug_cont",
    "ts_drug_rev",
    "ts_fixed10",
    "ts_label_number",
    "ts_label_prefix",
    "ts_leaves100",
    "ts_leaves20",
    "ts_leaves200",
    "ts_leaves60",
    "ts_nostd",
    "ts_prefix10",
    "ts_prefix11",
    "ts_prefix12",
    "ts_prefix13",
    "ts_prefix14",
    "ts_prefix15",
    "ts_prefix16",
    "ts_prefix17",
    "ts_prefix18",
    "ts_prefix19",
    "ts_prefix3",
    "ts_prefix4",
    "ts_prefix5",
    "ts_prefix6",
    "ts_prefix7",
    "ts_prefix8",
    "ts_prefix9",
    "ts_range3_6",
];

fn scored(label: &str, stream_path: &Path, uid: &str) -> Arc<Table> {
    let root = support::repo_root();
    let bytes = std::fs::read(stream_path).unwrap();
    let archive = dms_strfmt::container::read_archive(&bytes, &ArchiveLimits::default()).unwrap();
    let stream = Stream::from_document(&archive.document).unwrap();
    let context = ExecContext {
        cancel: Default::default(),
        files: FileResolver {
            data_dirs: vec![root.join("corpus").join(label)],
        },
        stream_properties: stream.properties.clone().map(Arc::new),
        attachments: Arc::new(
            archive
                .attachments
                .into_iter()
                .map(|a| (a.name, a.bytes.into()))
                .collect(),
        ),
        decimal_places: Some(15),
        export_dir: None,
        python: None,
    };
    let results = Plan::new(&stream).evaluate(&[uid], &context);
    match results.get(uid).unwrap() {
        Ok(NodeOutput::Data(table)) => Arc::clone(table),
        other => panic!("{}: {other:?}", stream_path.display()),
    }
}

#[test]
fn twostep_build_nodes_find_modelers_clusters() {
    let root = support::repo_root();
    let mut cases: Vec<(String, String)> = vec![("models".into(), "twostep_default".into())];
    let mut names: Vec<String> = std::fs::read_dir(root.join("corpus/twostep"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "str"))
        .map(|p| p.file_stem().unwrap().to_string_lossy().into_owned())
        .collect();
    names.sort();
    cases.extend(names.into_iter().map(|n| ("twostep".to_string(), n)));

    let mut failures = Vec::new();
    for (label, case) in &cases {
        let data = root.join("oracle").join(label).join(case).join("data");
        let oracle = std::fs::read_dir(&data)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.to_string_lossy().contains("_applytwostep_"))
            .unwrap();
        let uid = oracle
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .rsplit('_')
            .next()
            .unwrap()
            .to_string();
        let text = std::fs::read_to_string(&oracle).unwrap();
        let mut lines = text.lines().filter(|line| !line.is_empty());
        let header = support::parse_csv_line(lines.next().unwrap());
        let column = header.iter().position(|c| c.starts_with("$T-")).unwrap();
        let theirs: Vec<String> = lines
            .map(|line| {
                support::parse_csv_line(line)[column]
                    .trim_matches('"')
                    .to_string()
            })
            .collect();

        let table = scored(
            label,
            &root.join("corpus").join(label).join(format!("{case}.str")),
            &uid,
        );
        let position = table
            .model()
            .position(&header[column])
            .unwrap_or_else(|| panic!("{case}: no {}", header[column]));
        let ours: Vec<String> = table
            .rows()
            .iter()
            .map(|row| row[position].to_string())
            .collect();

        // The same clusters: our names map one to one onto Modeler's.
        let mut mapping: HashMap<&str, &str> = HashMap::new();
        let same_partition = ours.len() == theirs.len()
            && ours
                .iter()
                .zip(&theirs)
                .all(|(a, b)| *mapping.entry(a).or_insert(b) == b.as_str())
            && {
                let mut targets: Vec<&&str> = mapping.values().collect();
                targets.sort();
                targets.dedup();
                targets.len() == mapping.len()
            };
        let same_names = ours == theirs;
        println!("{case}: same clusters {same_partition}, same names {same_names}");
        if !same_partition || (SAME_NAMES.contains(&case.as_str()) && !same_names) {
            failures.push(case.clone());
        }
    }
    assert!(failures.is_empty(), "cases that differ: {failures:?}");
}

/// The team's `cluster_analysis` stream needs CF-tree rebuilds (see the `dms_algo::twostep`
/// module docs). The trained model has Modeler's four clusters of 187, 141, 153 and 369 records,
/// and the records downstream are scored as Modeler scores them.
#[test]
fn twostep_rebuilds_the_tree_for_the_team_stream() {
    let root = support::repo_root();
    let path = root.join("corpus/team/cluster_analysis.str");
    let bytes = std::fs::read(&path).unwrap();
    let archive = dms_strfmt::container::read_archive(&bytes, &ArchiveLimits::default()).unwrap();
    let stream = Stream::from_document(&archive.document).unwrap();
    let context = ExecContext {
        files: FileResolver {
            data_dirs: vec![root.join("corpus/team")],
        },
        attachments: Arc::new(
            archive
                .attachments
                .into_iter()
                .map(|a| (a.name, Arc::from(a.bytes)))
                .collect(),
        ),
        stream_properties: stream.properties.clone().map(Arc::new),
        decimal_places: Some(15),
        ..ExecContext::default()
    };
    let uid = "id1K2WUYTIL93";
    let merge = "id2I8WD26HL2R";
    let results = Plan::new(&stream).evaluate(&[uid, merge], &context);
    let Some(Ok(NodeOutput::Data(scored))) = results.get(merge) else {
        panic!("{:?}", results.get(merge));
    };
    let column = scored
        .model()
        .fields()
        .iter()
        .position(|f| f.name == "$T-TwoStep")
        .unwrap();
    let scores = ["cluster-1", "cluster-2", "cluster-3", "cluster-4"].map(|name| {
        scored
            .rows()
            .iter()
            .filter(|row| row[column].to_string() == name)
            .count()
    });
    assert_eq!(scores, [195, 153, 174, 328]);
    let Some(Ok(NodeOutput::Model(trained))) = results.get(uid) else {
        panic!("{:?}", results.get(uid));
    };
    let dms_pmml::Model::Clustering(model) = &trained.model else {
        panic!("not a clustering model");
    };
    let sizes: Vec<f64> = model.clusters.iter().filter_map(|c| c.size).collect();
    assert_eq!(sizes, [187.0, 141.0, 153.0, 369.0]);
}
